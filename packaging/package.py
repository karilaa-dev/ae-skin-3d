"""Build a drag-to-Applications macOS disk image from the native executable."""
import argparse
import plistlib
import shutil
import subprocess
import tempfile
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
APP_NAME = "AE Skin 3D"


def build_app(app, executable, version):
    contents = app / "Contents"
    binary = contents / "MacOS" / "ae-skin-3d"
    binary.parent.mkdir(parents=True)
    shutil.copyfile(executable, binary)
    binary.chmod(0o755)

    resources = contents / "Resources"
    resources.mkdir()
    # Existing releases look for these exact bundle and icon paths when validating updates.
    # Finder localizes the matching on-disk bundle name via InfoPlist.strings.
    shutil.copyfile(ROOT / "packaging/ae-skin-3d.icns", resources / "MCSkin3D.icns")
    localized = resources / "en.lproj"
    localized.mkdir()
    with (localized / "InfoPlist.strings").open("wb") as strings:
        plistlib.dump({"CFBundleDisplayName": APP_NAME, "CFBundleName": APP_NAME}, strings)

    with (contents / "Info.plist").open("wb") as info:
        plistlib.dump({
            "CFBundleName": APP_NAME,
            "CFBundleDisplayName": "MCSkin3D",
            "CFBundleDevelopmentRegion": "en",
            "CFBundleIdentifier": "org.mcskin3d.editor",
            "CFBundleExecutable": binary.name,
            "CFBundlePackageType": "APPL",
            "CFBundleIconFile": "MCSkin3D.icns",
            "CFBundleShortVersionString": version,
            "CFBundleVersion": version,
            "NSHighResolutionCapable": True,
            "CFBundleDocumentTypes": [{
                "CFBundleTypeName": "PNG skin",
                "CFBundleTypeRole": "Editor",
                "LSHandlerRank": "Alternate",
                "LSItemContentTypes": ["public.png"],
            }],
        }, info)

    subprocess.run(["/usr/bin/codesign", "--force", "--sign", "-", app], check=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path, help="native macOS executable")
    parser.add_argument("output", type=Path, help="destination .dmg file")
    args = parser.parse_args()
    args.output.parent.mkdir(parents=True, exist_ok=True)
    with (ROOT / "Cargo.toml").open("rb") as manifest:
        version = tomllib.load(manifest)["package"]["version"]

    with tempfile.TemporaryDirectory(dir=args.output.parent) as scratch:
        stage = Path(scratch) / "volume"
        build_app(stage / "MCSkin3D.app", args.binary, version)
        (stage / "Applications").symlink_to("/Applications", target_is_directory=True)
        image = Path(scratch) / "AE Skin 3D.dmg"
        subprocess.run([
            "/usr/bin/hdiutil", "create", "-srcfolder", stage, "-volname", APP_NAME,
            "-fs", "HFS+", "-format", "UDZO", image,
        ], check=True)
        image.replace(args.output)


if __name__ == "__main__":
    main()
