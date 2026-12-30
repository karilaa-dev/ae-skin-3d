"""Offline checks for build metadata and the files shared by native downloads."""
import base64
import io
import xml.etree.ElementTree as ET
import re
import shutil
import sys
import tempfile
import unittest
from pathlib import Path
from zipfile import ZipFile

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "packaging"))

import build_info
import sparkle
import winsparkle
from resources import resources
from windows import common_controls, compile_resources, records


class Distribution(unittest.TestCase):
    def test_terrain_metal_bindings_match_the_renderer(self):
        # Symbol names can change each time the GLSL optimizer runs.
        # Match buffer *types*, since either ordering produces valid Metal.
        source = (ROOT / "assets/shaders/terrain.vert.metal").read_text()
        types = dict(re.findall(r"struct\s+(\w+)\s*\{([^}]*)\};", source))
        bindings = re.findall(r"constant\s+(\w+)\s*&\s*\w+\s*\[\[buffer\((\d+)\)\]\]", source)
        slots = {int(index): types[name] for name, index in bindings}
        self.assertEqual(set(slots), {0, 1})
        self.assertIn("float4x4", slots[0], "Camera must occupy vertex uniform 0")
        self.assertRegex(slots[1], r"float4\s+\w+\[256\]", "Light table must occupy vertex uniform 1")
        attributes = re.findall(r"\b(\w+)\s+\w+\s*\[\[attribute\((\d+)\)\]\]", source)
        self.assertEqual({int(i): fmt for fmt, i in attributes},
                         {**dict.fromkeys(range(7), "float4"), 7: "uint4"})

    def test_development_defaults_follow_the_manifest(self):
        self.assertEqual((ROOT / "src/storage/build.blood").read_text(), build_info.build_info({}))

    def test_pr_downloads_have_a_time_without_a_release_identity(self):
        source = build_info.build_info({"AE_SKIN_BUILD_UTC": "2026-02-01T00:03:00Z"})
        self.assertIn('BUILD_UTC: str = "2026-02-01T00:03:00Z"', source)
        self.assertIn('BUILD_TAG: str = ""', source)
        self.assertIn("BUILD_RUN: u64 = 0", source)
        for invalid in ("2026-2-01T00:03:00Z", "2026-02-30T00:03:00Z", "2026-02-01T00:03:00"):
            with self.subTest(invalid=invalid), self.assertRaises(ValueError):
                build_info.build_info({"AE_SKIN_BUILD_UTC": invalid})

    def test_nightly_and_tag_identity(self):
        env = {"AE_SKIN_BUILD_CHANNEL": "nightly", "AE_SKIN_BUILD_RUN": "82",
               "AE_SKIN_BUILD_UTC": "2026-02-01T00:03:00Z", "AE_SKIN_NIGHTLY_DATE": "2026-02-01"}
        source = build_info.build_info(env)
        self.assertIn('BUILD_CHANNEL: str = "nightly"', source)
        self.assertIn("BUILD_RUN: u64 = 82", source)
        self.assertIn('BUILD_UTC: str = "2026-02-01T00:03:00Z"', source)
        with self.assertRaises(ValueError):
            build_info.build_info(dict(env, AE_SKIN_NIGHTLY_DATE="2026-02-02"))
        tag = "v" + build_info.VERSION
        channel = "prerelease" if "-" in tag.split("+")[0] else "stable"
        env.update(AE_SKIN_BUILD_CHANNEL=channel, AE_SKIN_BUILD_TAG=tag,
                   AE_SKIN_NIGHTLY_DATE="", GITHUB_REF_TYPE="tag", GITHUB_REF_NAME=tag)
        self.assertIn(f'BUILD_TAG: str = "{tag}"', build_info.build_info(env))
        with self.assertRaises(ValueError):
            build_info.build_info(dict(env, GITHUB_REF_NAME="v9.9.9-invalid"))
        with self.assertRaises(ValueError):
            build_info.build_info(dict(env, AE_SKIN_BUILD_TAG="wrong-tag"))

    def test_native_windows_manifest_keeps_dpi(self):
        old = b'<assembly xmlns="urn:schemas-microsoft-com:asm.v1"><dpi>PerMonitorV2</dpi></assembly>'
        root = ET.fromstring(common_controls(old))
        self.assertEqual(root.findtext("{*}dpi"), "PerMonitorV2")
        identity = root.find(".//{*}assemblyIdentity")
        self.assertEqual(identity.get("name"), "Microsoft.Windows.Common-Controls")
        self.assertEqual(identity.get("version"), "6.0.0.0")
        with self.assertRaises(ValueError):
            common_controls(b"<assembly/>")

    def test_sparkle_identity_and_nightly_order(self):
        env = dict(AE_SKIN_BUILD_CHANNEL="nightly", AE_SKIN_BUILD_RUN="82", GITHUB_RUN_ATTEMPT="2",
                   AE_SKIN_BUILD_UTC="2026-01-02T03:04:05Z", AE_SKIN_NIGHTLY_DATE="2026-01-02")
        older = dict(env, AE_SKIN_BUILD_RUN="999", AE_SKIN_BUILD_UTC="2026-01-02T03:04:04Z")
        with self.assertRaises(ValueError):
            sparkle.settings(env, "")
        key = base64.b64encode(bytes(range(32))).decode()
        info = sparkle.settings(env, key)
        self.assertGreater(int(info["CFBundleVersion"]), int(sparkle.build_number(older)))
        self.assertTrue(info["SURequireSignedFeed"] and info["SUVerifyUpdateBeforeExtraction"])
        self.assertFalse(info["SUEnableAutomaticChecks"])
        win = ET.fromstring(winsparkle.appcast(env, "edsig", 456, "<b>Notes</b>"))
        enclosure = win.find("./channel/item/enclosure")
        self.assertEqual(enclosure.get("url"), sparkle.RELEASES +
                         "/download/nightly/ae-skin-3d-windows-x86_64-nightly-82.2-2026-01-02.exe")
        self.assertEqual(enclosure.get(sparkle.NS + "edSignature"), "edsig")
        self.assertEqual(enclosure.get(sparkle.NS + "version"), info["CFBundleVersion"])
        self.assertEqual(enclosure.get(sparkle.NS + "os"), "windows-x64")
        self.assertNotIn("<b>", win.findtext("./channel/item/description"))
        feed = ET.fromstring(sparkle.appcast(env, "signature", 234, "One < Two & Three"))
        self.assertEqual(feed.findtext("./channel/{*}bundleIdentifier"), "org.furryllc.aeskin3d")
        item = feed.find("./channel/item")
        self.assertEqual(item.findtext(sparkle.NS + "version"), info["CFBundleVersion"])
        self.assertEqual(item.findtext("description"), "One < Two & Three")
        enclosure = item.find("enclosure")
        self.assertEqual(enclosure.get("url"), sparkle.RELEASES +
                         "/download/nightly/ae-skin-3d-macos-arm64-nightly-82.2-2026-01-02.dmg")
        self.assertEqual(enclosure.get(sparkle.NS + "edSignature"), "signature")
        self.assertEqual(enclosure.get("length"), "234")
        tag = "v" + build_info.VERSION
        channel = "prerelease" if "-" in tag.split("+")[0] else "stable"
        env.update(AE_SKIN_BUILD_CHANNEL=channel, AE_SKIN_BUILD_TAG=tag, AE_SKIN_NIGHTLY_DATE="")
        self.assertEqual(sparkle.release_target(env), (tag.replace("+", "%2B"), "ae-skin-3d-macos-arm64.dmg"))

    def test_runtime_files(self):
        paths = {relative.as_posix() for _, relative in resources()}
        for path in ("assets/Steve.png", "assets/Models/Players/Steve.xml", "assets/Quick Picks.swtch",
                     "assets/world/blocks.png", "assets/world/states.json.gz", "assets/world-sky.png",
                     "assets/Languages/English.lang", "assets/icons/LICENSE-LUCIDE",
                     "packaging/ae-skin-3d.png", "assets/CREDITS.txt", "LICENSE"):
            self.assertIn(path, paths)
        for name in ("preview", "terrain"):
            for stage in ("vert", "frag"):
                for suffix in ("spv", "metal"):
                    self.assertIn(f"assets/shaders/{name}.{stage}.{suffix}", paths)
        self.assertFalse(any(path.endswith((".java", ".py", ".pyc")) for path in paths))

    @unittest.skipUnless(shutil.which("llvm-rc"), "needs the LLVM resource compiler")
    def test_windows_resource_table_preserves_icons_version_and_all_files(self):
        with tempfile.TemporaryDirectory() as work:
            entries = {(kind, name): raw for kind, name, lang, raw
                       in records(compile_resources(Path(work), (b"dll", b"key", b"license"))) if lang == 0x0409}
        self.assertEqual([entries[10, i] for i in (2, 3, 4)], [b"dll", b"key", b"license"])
        self.assertIn((3, 1), entries)
        self.assertIn((14, 1), entries)
        self.assertIn(build_info.VERSION.encode("utf-16le"), entries[16, 1])
        self.assertNotIn((24, 1), entries, "Blood already embeds a DPI-aware manifest")
        with ZipFile(io.BytesIO(entries[10, 1])) as archive:
            self.assertLessEqual(len(archive.infolist()), 1024)
            self.assertLessEqual(len(entries[10, 1]), 33554432)
            self.assertEqual(set(archive.namelist()), {path.as_posix() for _, path in resources()})
            for source, relative in resources():
                self.assertEqual(archive.read(relative.as_posix()), source.read_bytes(), relative)


if __name__ == "__main__":
    unittest.main()
