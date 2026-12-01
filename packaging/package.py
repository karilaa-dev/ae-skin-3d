"""Build a drag-to-Applications macOS disk image from the native executable."""
import argparse
import plistlib
import shutil
import subprocess
import tempfile
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def build_app(app, executable, version):
    contents = app / "Contents"
    binary = contents / "MacOS" / "ae-skin-3d"
    binary.parent.mkdir(parents=True)
    shutil.copyfile(executable, binary)
    binary.chmod(0o755)

    resources = contents / "Resources"
    resources.mkdir()
    shutil.copyfile(ROOT / "packaging/MCSkin3D.icns", resources / "MCSkin3D.icns")
    with (contents / "Info.plist").open("wb") as info:
        plistlib.dump({
            "CFBundleName": "MCSkin3D",
            "CFBundleDisplayName": "MCSkin3D",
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
        image = Path(scratch) / "MCSkin3D.dmg"
        subprocess.run([
            "/usr/bin/hdiutil", "create", "-srcfolder", stage, "-volname", "MCSkin3D",
            "-fs", "HFS+", "-format", "UDZO", image,
        ], check=True)
        image.replace(args.output)


if __name__ == "__main__":
    main()
