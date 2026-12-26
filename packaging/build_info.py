"""Read the Blood manifest and stamp the CI checkout before loading its workspace."""
from datetime import datetime
import os
from pathlib import Path
import re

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
    if channel:
        if channel not in ("nightly", "stable", "prerelease") or run <= 0:
            raise ValueError("Expected a release channel and a positive CI run number")
        datetime.strptime(utc, "%Y-%m-%dT%H:%M:%SZ")
        if channel == "nightly":
            if tag or date != utc[:10]:
                raise ValueError("Nightly date must match the UTC build date")
        elif tag != "v" + VERSION or date or (channel == "prerelease") != ("-" in tag.split("+")[0]):
            raise ValueError("Release tag, channel and package.blood do not match")
    elif tag or run or date or utc:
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
