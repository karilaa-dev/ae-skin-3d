"""Exercise the rolling release script offline with a local stand-in for gh."""

import json
import os
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
HEAD = "b" * 40
BASE = "a" * 40
GH = r"""#!/usr/bin/env bash
set -eu
echo "$*" >> "$RUNNER_TEMP/calls"
case "$*" in
    "api "*/git/matching-refs/tags/nightly*) echo "$BASE" ;;
    "api "*/compare/*) cat "$RUNNER_TEMP/comparison" ;;
    "api "*/commits\?*) jq "${!#}" "$RUNNER_TEMP/recent" ;;
    "api --paginate "*) jq -r "${!#}" "$RUNNER_TEMP/releases" ;;
    "api --method PATCH "*|"release "*) ;;
    *) exit 1 ;;
esac
"""


class NightlyRelease(unittest.TestCase):
    def publish(self, base, messages, status="ahead", *, has_release=True,
                previous="Nightly 81.1 · 2026-01-01", previous_utc=None, expect_skip=False):
        with tempfile.TemporaryDirectory() as path:
            tmp = Path(path)
            gh = tmp / "gh"
            gh.write_text(GH)
            gh.chmod(0o755)
            commits = [
                {"sha": HEAD if i == len(messages) else f"{i:07d}" + "0" * 33,
                 "commit": {"message": message}}
                for i, message in enumerate(messages, 1)
            ]
            (tmp / "comparison").write_text(json.dumps({
                "status": status, "commits": commits, "total_commits": len(commits),
            }))
            (tmp / "recent").write_text(json.dumps(commits[::-1]))
            body = f"<!-- ae-skin-build-utc: {previous_utc} -->\n\nNotes" if previous_utc else "Notes"
            releases = [{"tag_name": "nightly", "name": previous, "body": body}] if has_release else []
            (tmp / "releases").write_text(json.dumps(releases))
            for target in ("windows-x86_64.exe", "macos-arm64.dmg", "linux-x86_64.AppImage"):
                stem, ext = target.split(".")
                (tmp / f"ae-skin-3d-{stem}-2026-01-02.{ext}").touch()
            (tmp / "ae-skin-3d-appcast.xml").write_bytes(b"signed")
            (tmp / "ae-skin-3d-windows-appcast.xml").write_bytes(b"signed")
            env = dict(os.environ, PATH=path + os.pathsep + os.environ["PATH"], BASE=base,
                       GITHUB_REF="refs/heads/main", GITHUB_SHA=HEAD, GITHUB_REPOSITORY="test/app",
                       GITHUB_SERVER_URL="https://example.org", GITHUB_RUN_NUMBER="1",
                       AE_SKIN_BUILD_RUN="82", AE_SKIN_BUILD_UTC="2026-01-02T03:04:05Z",
                       GITHUB_RUN_ATTEMPT="1", AE_SKIN_NIGHTLY_DATE="2026-01-02", RUNNER_TEMP=path)
            subprocess.run(["bash", ROOT / "packaging/publish-release.sh", tmp], check=True, env=env)
            calls = (tmp / "calls").read_text()
            if status == "behind" or expect_skip:
                self.assertNotIn("release ", calls)
                self.assertNotIn("PATCH", calls)
                return
            feed = "ae-skin-3d-appcast-nightly-82.1-2026-01-02.xml"
            winfeed = feed.replace("3d-appcast", "3d-windows-appcast")
            self.assertIn(winfeed, calls)
            self.assertIn(winfeed, (tmp / "ae-skin-3d-SHA256SUMS-nightly-82.1-2026-01-02.txt").read_text())
            self.assertIn(feed, calls)
            self.assertEqual((tmp / feed).read_bytes(), b"signed")
            self.assertIn(feed, (tmp / "ae-skin-3d-SHA256SUMS-nightly-82.1-2026-01-02.txt").read_text())
            self.assertIn("release edit nightly", calls)
            self.assertIn("--title Nightly 82.1 ", calls)
            self.assertEqual("release create nightly" in calls, not has_release)
            self.assertEqual("PATCH" in calls, bool(base and base != HEAD))
            notes = (tmp / "nightly-notes.md").read_text()
            self.assertTrue(notes.startswith("<!-- ae-skin-build-utc: 2026-01-02T03:04:05Z -->\n"))
            self.assertEqual(notes.count("/releases/download/nightly/"), 4)
            self.assertIn("<!-- ae-skin-nightly-changelog -->", notes)
            self.assertIn("<!-- /ae-skin-nightly-changelog -->", notes)
            return notes

    def test_latest_commits_first_with_full_comparison(self):
        notes = self.publish(BASE, [f"Change {i}" for i in range(9)] + ["Fix [UI](url)\n\nDetails"])
        self.assertIn(f"/commit/{HEAD}) Fix \\[UI\\](url)", notes)
        self.assertLess(notes.index("Fix"), notes.index("Change 8"))
        self.assertNotIn("Details", notes)
        self.assertNotIn("Change 1", notes)
        self.assertIn("Change 2", notes)
        self.assertIn(f"View all 10 commits](https://example.org/test/app/compare/{BASE}...{HEAD})", notes)

    def test_first_nightly_and_rebuild(self):
        notes = self.publish("", ["First", "Second"], has_release=False)
        self.assertLess(notes.index("Second"), notes.index("First"))
        self.assertIn("Recent commits", notes)
        self.assertIn("same commit", self.publish(HEAD, []))

    def test_recreate_deleted_release_uses_existing_tag_for_comparison(self):
        notes = self.publish(BASE, ["Continue nightly numbering"], has_release=False)
        self.assertIn("Changes since the previous nightly", notes)
        self.assertIn("-nightly-82.1-2026-01-02", notes)

    def test_small_push_uses_the_actual_commit_links(self):
        notes = self.publish(BASE, ["Update the preview", "Fix a crash"])
        self.assertIn(f"[`bbbbbbb`](https://example.org/test/app/commit/{HEAD}) Fix a crash", notes)
        self.assertLess(notes.index("Fix a crash"), notes.index("Update the preview"))
        self.assertNotIn("View all", notes)

    def test_older_build_cannot_replace_nightly(self):
        self.publish(BASE, [], status="behind")

    def test_build_time_orders_same_commit_retries_across_run_counter_resets(self):
        self.publish(HEAD, [], previous="Nightly 999.1 · 2026-01-02", previous_utc="2026-01-02T03:04:04Z")
        self.publish(HEAD, [], previous="Nightly 1.1 · 2026-01-02", previous_utc="2026-01-02T03:04:06Z",
                     expect_skip=True)
        self.publish(HEAD, [], previous="Nightly 82.1 · 2026-01-02", previous_utc="2026-01-02T03:04:05Z")

    def test_older_titles_order_by_day_then_run_and_attempt(self):
        self.publish(HEAD, [], previous="Nightly 999.1 · 2026-01-01")
        for previous in ("Nightly 1.1 · 2026-01-03", "Nightly 83.1 · 2026-01-02", "Nightly 82.2 · 2026-01-02"):
            with self.subTest(previous=previous):
                self.publish(HEAD, [], previous=previous, expect_skip=True)

    def test_version_tags_publish_exact_download_names_and_checksums(self):
        for channel, tag in (("stable", "v1.0.0"), ("prerelease", "v1.1.0-rc.1")):
            with self.subTest(channel=channel), tempfile.TemporaryDirectory() as directory:
                tmp = Path(directory)
                gh = tmp / "gh"
                gh.write_text(GH)
                gh.chmod(0o755)
                downloads = ["ae-skin-3d-windows-x86_64.exe", "ae-skin-3d-macos-arm64.dmg",
                             "ae-skin-3d-linux-x86_64.AppImage"]
                for name in downloads:
                    (tmp / name).write_bytes(name.encode())
                (tmp / "ae-skin-3d-appcast.xml").write_bytes(b"signed")
                (tmp / "ae-skin-3d-windows-appcast.xml").write_bytes(b"signed")
                env = dict(os.environ, PATH=directory + os.pathsep + os.environ["PATH"],
                           GITHUB_REF=f"refs/tags/{tag}", GITHUB_REF_NAME=tag, GITHUB_REPOSITORY="test/app",
                           AE_SKIN_BUILD_RUN="83", AE_SKIN_BUILD_CHANNEL=channel, AE_SKIN_NIGHTLY_DATE="",
                           RUNNER_TEMP=directory)
                subprocess.run(["bash", ROOT / "packaging/publish-release.sh", tmp], env=env, check=True)
                command = (tmp / "calls").read_text().strip()
                self.assertTrue(command.startswith(f"release create {tag} --verify-tag "))
                self.assertEqual("--prerelease --latest=false" in command, channel == "prerelease")
                self.assertTrue(command.endswith(" ".join(downloads + ["appcast.xml", "windows-appcast.xml", "SHA256SUMS.txt"])))
                self.assertEqual((tmp / "build-id.md").read_text(), "<!-- ae-skin-build-run: 83 -->\n")
                subprocess.run(["sha256sum", "--check", "--quiet", "SHA256SUMS.txt"], check=True, cwd=tmp)


if __name__ == "__main__":
    unittest.main()
