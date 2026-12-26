"""Offline checks for build metadata and the files shared by native downloads."""
import io
from pathlib import Path
import shutil
import sys
import tempfile
import unittest
from zipfile import ZipFile

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "packaging"))

import build_info
from resources import resources
from windows import compile_resources, records


class Distribution(unittest.TestCase):
    def test_development_defaults_follow_the_manifest(self):
        self.assertEqual((ROOT / "src/storage/build.blood").read_text(), build_info.build_info({}))

    def test_nightly_and_tag_identity(self):
        env = dict(AE_SKIN_BUILD_CHANNEL="nightly", AE_SKIN_BUILD_RUN="82",
                   AE_SKIN_BUILD_UTC="2026-02-01T00:03:00Z", AE_SKIN_NIGHTLY_DATE="2026-02-01")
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
                       in records(compile_resources(Path(work))) if lang == 0x0409}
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
