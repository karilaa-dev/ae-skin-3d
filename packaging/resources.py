"""Ship the same read-only assets in the AppImage, Mac bundle and Windows EXE."""
from pathlib import Path
import shutil
import sys

from build_info import ROOT, SDK


def resources():
    for path in sorted((ROOT / "assets").rglob("*")):
        if path.is_file() and path.suffix not in {".py", ".pyc", ".java", ".class", ".vert", ".frag"}:
            yield path, path.relative_to(ROOT)
    for name in ("LICENSE", "packaging/ae-skin-3d.png"):
        yield ROOT / name, Path(name)
    for path in sorted((SDK / "licenses").glob("*.txt")):
        yield path, Path("licenses") / path.name
    for name in ("LICENSE", "THIRD-PARTY-NOTICES.md", "UNICODE-LICENSE.txt"):
        path = ROOT / "target/blood" / name
        if path.is_file():
            yield path, Path("licenses") / f"Blood-{name}"


def copy_resources(directory):
    for source, relative in resources():
        dest = directory / relative
        dest.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(source, dest)


if __name__ == "__main__":
    copy_resources(Path(sys.argv[1]))
