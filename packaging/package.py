"""Package the just-built native executable as Minimal and Full desktop downloads."""
import argparse
import plistlib
import shutil
import subprocess
import tarfile
import tempfile
import tomllib
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def bundle(stage, executable, platform, version):
    if platform == "macos":
        contents = stage / "MCSkin3D.app" / "Contents"
        binary = contents / "MacOS" / "ae-skin-3d"
        resources = contents / "Resources"
        resources.mkdir(parents=True)
        shutil.copy2(ROOT / "packaging/MCSkin3D.icns", resources)
        with (contents / "Info.plist").open("wb") as info:
            plistlib.dump({
                "CFBundleName": "MCSkin3D", "CFBundleDisplayName": "MCSkin3D",
                "CFBundleIdentifier": "org.mcskin3d.editor",
                "CFBundleExecutable": binary.name, "CFBundlePackageType": "APPL",
                "CFBundleIconFile": "MCSkin3D.icns",
                "CFBundleShortVersionString": version,
                "CFBundleVersion": version, "NSHighResolutionCapable": True,
                "CFBundleDocumentTypes": [{
                    "CFBundleTypeName": "PNG skin", "CFBundleTypeRole": "Editor",
                    "LSHandlerRank": "Alternate", "LSItemContentTypes": ["public.png"],
                }],
            }, info)
    else:
        binary = stage / ("ae-skin-3d.exe" if platform == "windows" else "ae-skin-3d")
        if platform == "linux":
            shutil.copy2(ROOT / "packaging/MCSkin3D.png", stage)
    binary.parent.mkdir(parents=True, exist_ok=True)
    shutil.copy2(executable, binary)
    binary.chmod(0o755)
    for name in ["LICENSE", "README.md", "assets/CREDITS.txt"]:
        shutil.copy2(ROOT / name, stage)
    shutil.copy2(ROOT / "assets/icons/LICENSE-LUCIDE", stage)
    shutil.copy2(ROOT / "crates/library/assets/OfficialCapes/README.md", stage / "Cape credits.md")


def archive(folder, output, platform):
    if platform == "macos":
        # Full adds resources after Minimal is archived, so each edition needs its own seal.
        subprocess.run(
            ["/usr/bin/codesign", "--force", "--sign", "-", folder / "MCSkin3D.app"],
            check=True,
        )
    if platform == "linux":
        with tarfile.open(str(output) + ".tar.gz", "w:gz") as tar:
            tar.add(folder, arcname="MCSkin3D")
    else:
        with zipfile.ZipFile(str(output) + ".zip", "w", zipfile.ZIP_DEFLATED) as zip_file:
            for file in sorted(folder.rglob("*")):
                if file.is_file():
                    zip_file.write(file, file.relative_to(folder))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("platform", choices=["macos", "linux", "windows"])
    parser.add_argument("arch", choices=["x86_64", "aarch64"])
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    args.output.mkdir(parents=True, exist_ok=True)
    version = tomllib.loads((ROOT / "Cargo.toml").read_text())["package"]["version"]
    with tempfile.TemporaryDirectory() as scratch:
        stage = Path(scratch) / "MCSkin3D"
        stage.mkdir()
        bundle(stage, args.binary, args.platform, version)
        prefix = f"ae-skin-3d-{args.platform}-{args.arch}"
        archive(stage, args.output / f"{prefix}-Minimal", args.platform)
        resources = stage / "MCSkin3D.app/Contents/Resources" if args.platform == "macos" else stage
        shutil.copytree(ROOT / "extras", resources / "extras")
        archive(stage, args.output / f"{prefix}-Full", args.platform)


if __name__ == "__main__":
    main()
