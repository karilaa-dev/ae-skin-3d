"""Build a drag-to-Applications macOS disk image from the native executable."""
import argparse
import base64
import os
import json
import plistlib
import shutil
import subprocess
import tempfile
import time
from pathlib import Path

from build_info import ROOT, SDK, VERSION
from resources import copy_resources
import sparkle
from sparkle import BUNDLE_ID

APP_NAME = "AE Skin 3D"


def build_app(app, executable, version, public_key):
    contents = app / "Contents"
    binary = contents / "MacOS" / "ae-skin-3d"
    binary.parent.mkdir(parents=True)
    shutil.copyfile(executable, binary)
    binary.chmod(0o755)

    resources = contents / "Resources"
    resources.mkdir()
    copy_resources(resources)
    # Let iconutil encode the small icons. PNG in icp4/icp5 can look fine in
    # Preview but render as noise in Finder. Older updaters require this path.
    subprocess.run(["/usr/bin/iconutil", "-c", "icns", "-o", resources / "MCSkin3D.icns",
                    ROOT / "packaging/ae-skin-3d.iconset"], check=True)
    # Finder localizes the matching on-disk bundle name via InfoPlist.strings.
    localized = resources / "en.lproj"
    localized.mkdir()
    with (localized / "InfoPlist.strings").open("wb") as strings:
        plistlib.dump({"CFBundleDisplayName": APP_NAME, "CFBundleName": APP_NAME}, strings)

    # Apple's version fields require numeric components. The executable retains
    # the full package version, including prerelease identifiers and build metadata.
    bundle_version = version.partition("+")[0].partition("-")[0]
    with (contents / "Info.plist").open("wb") as info:
        plistlib.dump({
            "CFBundleName": APP_NAME,
            "CFBundleDisplayName": "MCSkin3D",
            "CFBundleDevelopmentRegion": "en",
            "CFBundleIdentifier": BUNDLE_ID,
            "CFBundleExecutable": binary.name,
            "CFBundlePackageType": "APPL",
            "CFBundleIconFile": "MCSkin3D.icns",
            "CFBundleShortVersionString": bundle_version,
            **sparkle.settings(os.environ, public_key),
            "NSPrincipalClass": "NSApplication",
            "NSHighResolutionCapable": True,
            "LSMinimumSystemVersion": "15.0",
            "CFBundleDocumentTypes": [{
                "CFBundleTypeName": "PNG skin",
                "CFBundleTypeRole": "Editor",
                "LSHandlerRank": "Alternate",
                "LSItemContentTypes": ["public.png"],
            }],
        }, info)


def embed_sdl(app, keychain, identity):
    # Ship the two arm64 libraries without the SDK frameworks' header links.
    contents = app / "Contents"
    binary = contents / "MacOS/ae-skin-3d"
    libraries = contents / "Frameworks"
    libraries.mkdir()
    for name in ("SDL3", "SDL3_ttf"):
        source = SDK / "lib" / f"lib{name}.dylib"
        library = libraries / source.name
        shutil.copyfile(source, library)
        library.chmod(0o755)
        subprocess.run(["install_name_tool", "-change", source,
                        f"@loader_path/../Frameworks/{library.name}", binary], check=True)
        subprocess.run(["install_name_tool", "-id", f"@rpath/{library.name}", library], check=True)
        sign(library, keychain, identity)


def embed_sparkle(app, scratch, keychain, identity):
    sparkle.extract(scratch)
    contents = app / "Contents"
    framework = contents / "Frameworks/Sparkle.framework"
    subprocess.run(["ditto", scratch / "Sparkle.framework", framework], check=True)
    shutil.copyfile(scratch / "LICENSE", contents / "Resources/Sparkle-LICENSE.txt")
    # Sign nested code from the inside out, preserving the versioned framework.
    version = framework / "Versions/B"
    for name in ("XPCServices/Downloader.xpc", "XPCServices/Installer.xpc", "Autoupdate", "Updater.app"):
        sign(version / name, keychain, identity)
    sign(framework, keychain, identity)


def sign(target, keychain, identity):
    options = ["--force"]
    if keychain:
        options += ["--keychain", keychain, "--sign", identity, "--timestamp"]
        if target.suffix != ".dmg":
            options += ["--options", "runtime"]
        else:
            options += ["--identifier", BUNDLE_ID + ".dmg"]
    else:
        options += ["--sign", "-"]
    subprocess.run(["/usr/bin/codesign", *options, target], check=True)
    subprocess.run(["/usr/bin/codesign", "--verify", "--strict", target], check=True)


def notarize(archive, staple_target, keychain):
    auth = ["--keychain", keychain, "--keychain-profile", "ae-skin-3d"]
    result = subprocess.check_output([
        "xcrun", "notarytool", "submit", archive, *auth, "--wait", "--output-format", "json",
    ], text=True)
    submission = json.loads(result)
    if submission["status"] != "Accepted":
        subprocess.run(["xcrun", "notarytool", "log", submission["id"], *auth], check=False)
        raise RuntimeError(f"Apple notarization {submission['id']}: {submission['status']}")
    subprocess.run(["xcrun", "stapler", "staple", staple_target], check=True)
    subprocess.run(["xcrun", "stapler", "validate", staple_target], check=True)


def create_image(stage, image, attempts=5):
    # hdiutil create fails intermittently on GitHub's macOS runners, for
    # example with "No such file or directory" on an intact staging folder.
    command = [
        "/usr/bin/hdiutil", "create", "-srcfolder", stage, "-volname", APP_NAME,
        "-fs", "HFS+", "-format", "UDZO", image,
    ]
    for attempt in range(1, attempts + 1):
        result = subprocess.run(command)
        if result.returncode == 0:
            return
        image.unlink(missing_ok=True)
        if attempt == attempts:
            raise subprocess.CalledProcessError(result.returncode, command)
        print(f"hdiutil create failed (attempt {attempt} of {attempts}); retrying", flush=True)
        time.sleep(5 * attempt)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path, help="native macOS executable")
    parser.add_argument("output", type=Path, help="destination .dmg file")
    parser.add_argument("--signing-keychain", type=Path,
                        help="keychain containing the Developer ID identity and notarytool profile")
    parser.add_argument("--signing-identity", help="Developer ID Application certificate fingerprint")
    args = parser.parse_args()
    if bool(args.signing_keychain) != bool(args.signing_identity):
        parser.error("--signing-keychain and --signing-identity must be supplied together")
    args.output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=args.output.parent) as scratch:
        scratch = Path(scratch)
        stage = scratch / "volume"
        public = os.environ.get("SPARKLE_PUBLIC_KEY")
        if not args.signing_keychain:
            # PR builds exercise real signatures with a disposable in-memory key.
            seed = base64.b64encode(os.urandom(32))
            public = sparkle.public_key(seed)
        app = stage / "MCSkin3D.app"
        build_app(app, args.binary, VERSION, public)
        embed_sdl(app, args.signing_keychain, args.signing_identity)
        embed_sparkle(app, scratch, args.signing_keychain, args.signing_identity)
        sign(app, args.signing_keychain, args.signing_identity)
        subprocess.run(["codesign", "--verify", "--strict", "--deep", app], check=True)
        if args.signing_keychain:
            archive = Path(scratch) / "app.zip"
            subprocess.run(["/usr/bin/ditto", "-c", "-k", "--keepParent", app, archive], check=True)
            notarize(archive, app, args.signing_keychain)
        (stage / "Applications").symlink_to("/Applications", target_is_directory=True)
        image = Path(scratch) / "AE Skin 3D.dmg"
        create_image(stage, image)
        if args.signing_keychain:
            sign(image, args.signing_keychain, args.signing_identity)
            notarize(image, image, args.signing_keychain)
        else:
            test = dict(AE_SKIN_BUILD_CHANNEL="nightly", AE_SKIN_BUILD_RUN="1", GITHUB_RUN_ATTEMPT="1",
                        AE_SKIN_BUILD_UTC="2026-01-01T00:00:00Z", AE_SKIN_NIGHTLY_DATE="2026-01-01")
            sparkle.sign_feed(scratch / "bin/sign_update", seed, image, scratch / "test.xml", test)
        image.replace(args.output)


if __name__ == "__main__":
    main()
