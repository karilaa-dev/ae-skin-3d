"""Pack WinSparkle into the portable executable and sign the final timestamped EXE."""
import base64
import html
import os
from pathlib import Path
import subprocess
import sys
from zipfile import ZipFile
import xml.etree.ElementTree as ET

from build_info import ROOT, VERSION
from dependencies import fetch
from sparkle import NS, RELEASES, build_number, release_target

SDK = "WinSparkle-0.9.4"
SHA256 = "6037df37fc263bd1650a1c4949681a9d40ffe991d01f35892a406cb5d103c976"


def updater_resources(env):
    key = env.get("SPARKLE_PUBLIC_KEY", "")
    if not key and not env.get("AE_SKIN_BUILD_CHANNEL"):
        # Unsigned local and PR builds never trust production updates.
        key = base64.b64encode(os.urandom(32)).decode()
    if len(key) != 44 or len(base64.b64decode(key, validate=True)) != 32:
        raise ValueError("Missing or invalid WinSparkle public key")
    url = f"https://github.com/vslavik/winsparkle/releases/download/v0.9.4/{SDK}.zip"
    with ZipFile(fetch(url, SHA256)) as archive:
        dll = archive.read(f"{SDK}/x64/Release/WinSparkle.dll")
        license_text = b"\n".join(archive.read(f"{SDK}/{f}") for f in ("COPYING", "COPYING.expat"))
    return dll, key.encode("ascii"), license_text


def appcast(env, signature, size, notes):
    tag, filename = release_target(env, windows=True)
    rss = ET.Element("rss", version="2.0")
    channel = ET.SubElement(rss, "channel")
    ET.SubElement(channel, "title").text = "AE Skin 3D"
    item = ET.SubElement(channel, "item")
    label = VERSION if tag != "nightly" else f"Nightly {env['AE_SKIN_BUILD_UTC']}"
    ET.SubElement(item, "title").text = f"AE Skin 3D {label}"
    ET.SubElement(item, "description").text = f"<p>{html.escape(notes)}</p>"
    ET.SubElement(item, "enclosure", {
        "url": f"{RELEASES}/download/{tag}/{filename}", "length": str(size),
        "type": "application/octet-stream", NS + "edSignature": signature,
        NS + "version": build_number(env), NS + "shortVersionString": label,
        NS + "os": "windows-x64",
    })
    return ET.tostring(rss, encoding="utf-8", xml_declaration=True)


if __name__ == "__main__":
    binary = Path(sys.argv[1])
    seed = os.environ.pop("SPARKLE_PRIVATE_KEY")
    signature = subprocess.check_output(
        ["node", ROOT / "packaging/update-key.mjs", binary], text=True,
        env=dict(os.environ, SPARKLE_PRIVATE_KEY=seed)).strip()
    if len(base64.b64decode(signature, validate=True)) != 64:
        raise ValueError("Invalid WinSparkle signature")
    notes = subprocess.check_output(["git", "log", "-1", "--format=%s"], text=True).strip()
    feed = appcast(os.environ, signature, binary.stat().st_size, notes)
    binary.with_name("ae-skin-3d-windows-appcast.xml").write_bytes(feed)
