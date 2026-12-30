"""Package Sparkle and sign the exact GitHub release assets, including rolling nightlies."""
import base64
import os
import re
import subprocess
import sys
import tempfile
from datetime import datetime, timezone
from pathlib import Path
from urllib.parse import quote
import xml.etree.ElementTree as ET

from build_info import VERSION, build_info
from dependencies import fetch

BUNDLE_ID = "org.furryllc.aeskin3d"
RELEASES = "https://github.com/karilaa-dev/ae-skin-3d/releases"
SPARKLE = "2.11.2"
SHA256 = "5bf1bedbee125ed4de7fa2499969976ba5bd8e2a5bd0c2e3a6ad8757178ac528"
NS = "{http://www.andymatuschak.org/xml-namespaces/sparkle}"
ET.register_namespace("sparkle", NS[1:-1])


def extract(directory):
    url = f"https://github.com/sparkle-project/Sparkle/releases/download/{SPARKLE}/Sparkle-{SPARKLE}.tar.xz"
    subprocess.run(["tar", "-xf", fetch(url, SHA256), "-C", directory,
                    "./Sparkle.framework", "./LICENSE", "./bin/sign_update"], check=True)


def build_number(env):
    # Sparkle orders CFBundleVersion numerically. Use the same second as
    # Blood's BUILD_UTC, independent of resets of the Actions run counter.
    stamp = env.get("AE_SKIN_BUILD_UTC")
    if not stamp:
        return "1"
    return str(int(datetime.strptime(stamp, "%Y-%m-%dT%H:%M:%SZ").replace(tzinfo=timezone.utc).timestamp()))


def public_key(seed):
    # Modern generate_keys exports the base64 encoding of a 32-byte seed.
    # Never pass a private value on a command line or inherit it in a child.
    raw = base64.b64decode(seed, validate=True)
    if len(raw) != 32:
        raise ValueError("Expected an AE Skin 3D Sparkle private seed")
    code = """
import Foundation
import CryptoKit
let key = try Curve25519.Signing.PrivateKey(rawRepresentation: FileHandle.standardInput.readDataToEndOfFile())
print(key.publicKey.rawRepresentation.base64EncodedString())
"""
    return subprocess.check_output(["swift", "-e", code], input=raw).decode().strip()


def settings(env, key):
    if not key or len(base64.b64decode(key, validate=True)) != 32:
        raise ValueError("Missing derived Sparkle public key")
    return {
        "CFBundleVersion": build_number(env),
        "SUFeedURL": RELEASES + "/latest/download/appcast.xml",
        "SUPublicEDKey": key,
        "SURequireSignedFeed": True,
        "SURequireFeedBundleIdentifier": True,
        "SUVerifyUpdateBeforeExtraction": True,
        "SUAllowsPackageUpdates": False,
        # Blood resolves exactly one release on startup or manual request.
        "SUEnableAutomaticChecks": False,
        "SUAllowsAutomaticUpdates": False,
        "SUAutomaticallyUpdate": False,
    }


def release_target(env, windows=False):
    build_info(env)
    tag = env.get("AE_SKIN_BUILD_TAG", "")
    suffix = ""
    if env.get("AE_SKIN_BUILD_CHANNEL") == "nightly":
        tag = "nightly"
        attempt = int(env["GITHUB_RUN_ATTEMPT"])
        if attempt < 1:
            raise ValueError("Expected a positive attempt")
        suffix = f"-nightly-{int(env['AE_SKIN_BUILD_RUN'])}.{attempt}-{env['AE_SKIN_NIGHTLY_DATE']}"
    if not tag:
        raise ValueError("Missing release identity")
    if windows:
        return quote(tag, safe=""), f"ae-skin-3d-windows-x86_64{suffix}.exe"
    return quote(tag, safe=""), f"ae-skin-3d-macos-arm64{suffix}.dmg"


def appcast(env, signature, size, notes):
    tag, filename = release_target(env)
    rss = ET.Element("rss", version="2.0")
    channel = ET.SubElement(rss, "channel")
    ET.SubElement(channel, "title").text = "AE Skin 3D"
    ET.SubElement(channel, NS + "bundleIdentifier").text = BUNDLE_ID
    item = ET.SubElement(channel, "item")
    label = VERSION if tag != "nightly" else f"Nightly {env['AE_SKIN_BUILD_UTC']}"
    ET.SubElement(item, "title").text = f"AE Skin 3D {label}"
    ET.SubElement(item, "link").text = f"{RELEASES}/tag/{tag}"
    ET.SubElement(item, NS + "version").text = build_number(env)
    ET.SubElement(item, NS + "shortVersionString").text = label
    ET.SubElement(item, NS + "minimumSystemVersion").text = "15.0"
    ET.SubElement(item, "description", {NS + "descriptionFormat": "plain-text"}).text = notes
    ET.SubElement(item, "enclosure", {
        "url": f"{RELEASES}/download/{tag}/{filename}", "length": str(size),
        "type": "application/octet-stream", NS + "edSignature": signature,
    })
    return ET.tostring(rss, encoding="utf-8", xml_declaration=True)


def sign_feed(tool, seed, image, output, env):
    def run(*args):
        # Some versions echo malformed input on failure. Keep diagnostics
        # private as well, and report only the operation that failed.
        result = subprocess.run([tool, "--ed-key-file", "-", *args], input=seed, capture_output=True)
        if result.returncode:
            raise RuntimeError(f"Sparkle signing or verification failed for {args[0]}")
        return result.stdout.decode().strip()

    signature = run("-p", image)
    if not re.fullmatch(r"[A-Za-z0-9+/]{86}==", signature):
        raise ValueError("Missing Sparkle archive signature")
    run("--verify", image, signature)
    notes = subprocess.check_output(["git", "log", "-1", "--format=%s"], text=True).strip()
    output.write_bytes(appcast(env, signature, image.stat().st_size, notes))
    run(output)
    run("--verify", output)
    # Re-read after sign_update has rewritten the XML.
    enclosure = ET.parse(output).find("./channel/item/enclosure")
    if enclosure.get(NS + "edSignature") != signature or int(enclosure.get("length")) != image.stat().st_size:
        raise ValueError("Signed appcast does not match the verified disk image")


if __name__ == "__main__":
    seed = os.environ.pop("SPARKLE_PRIVATE_KEY", "").strip().encode()
    if not seed or public_key(seed) != os.environ.get("SPARKLE_PUBLIC_KEY"):
        sys.exit("Missing or mismatched AE Skin 3D Sparkle signing keys in macos-signing")
    with tempfile.TemporaryDirectory() as directory:
        extract(directory)
        image = Path(sys.argv[1])
        sign_feed(Path(directory) / "bin/sign_update", seed, image,
                  image.with_name("ae-skin-3d-appcast.xml"), os.environ)
