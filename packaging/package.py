"""Build a drag-to-Applications macOS disk image from the native executable."""
import argparse
import json
import plistlib
import shutil
import subprocess
import tempfile
import time
from pathlib import Path

from build_info import ROOT, SDK, VERSION
from resources import copy_resources

APP_NAME = "AE Skin 3D"
BUNDLE_ID = "org.furryllc.aeskin3d"


def build_app(app, executable, version):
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
            "CFBundleVersion": bundle_version,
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
    # Existing installers reject symbolic links anywhere inside the bundle.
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
        stage = Path(scratch) / "volume"
        app = stage / "MCSkin3D.app"
        build_app(app, args.binary, VERSION)
        embed_sdl(app, args.signing_keychain, args.signing_identity)
        sign(app, args.signing_keychain, args.signing_identity)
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
        image.replace(args.output)


if __name__ == "__main__":
    main()
