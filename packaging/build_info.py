"""Read the Blood manifest and stamp the CI checkout before loading its workspace."""
import os
import re
from datetime import datetime
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SDK = ROOT / "target/sdl"


def manifest_field(name):
    manifest = (ROOT / "package.blood").read_text(encoding="utf-8")
    [value] = re.findall(rf'^    {name}: "([^"]+)"$', manifest, re.MULTILINE)
    if not re.fullmatch(r"\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?(?:\+[0-9A-Za-z.-]+)?", value, re.ASCII):
        raise ValueError(f"Invalid {name} in package.blood")
    return value


VERSION = manifest_field("version")
TOOLCHAIN = manifest_field("toolchain")


def build_info(env):
    channel = env.get("AE_SKIN_BUILD_CHANNEL", "")
    run = int(env.get("AE_SKIN_BUILD_RUN") or "0")
    tag = env.get("AE_SKIN_BUILD_TAG", "")
    utc = env.get("AE_SKIN_BUILD_UTC", "")
    date = env.get("AE_SKIN_NIGHTLY_DATE", "")

    if env.get("GITHUB_REF_TYPE") == "tag" and env["GITHUB_REF_NAME"] != "v" + VERSION:
        raise ValueError("Release tag must match the version in package.blood")
    # Test downloads have a build time but no release identity. The updater
    # compares these fixed-width UTC timestamps in chronological order.
    if channel or utc:
        built = datetime.strptime(utc, "%Y-%m-%dT%H:%M:%SZ")
        if built.isoformat() + "Z" != utc:
            raise ValueError("Expected a zero-padded UTC build time")
    if channel:
        if channel not in ("nightly", "stable", "prerelease") or run <= 0:
            raise ValueError("Expected a release channel and a positive CI run number")
        if channel == "nightly":
            if tag or date != utc[:10]:
                raise ValueError("Nightly date must match the UTC build date")
        elif tag != "v" + VERSION or date or (channel == "prerelease") != ("-" in tag.split("+")[0]):
            raise ValueError("Release tag, channel and package.blood do not match")
    elif tag or run or date:
        raise ValueError("Incomplete build identity")

    return f'''namespace skin

// packaging/build_info.py supplies these values for distribution builds.
pub const APP_VERSION: str = "{VERSION}"
pub const BUILD_CHANNEL: str = "{channel or 'stable'}"
pub const BUILD_TAG: str = "{tag}"
pub const BUILD_RUN: u64 = {run}
pub const BUILD_UTC: str = "{utc}"
'''


if __name__ == "__main__":
    (ROOT / "src/storage/build.blood").write_text(build_info(os.environ), encoding="utf-8", newline="\n")
