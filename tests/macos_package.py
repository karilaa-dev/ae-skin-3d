"""Copy the app as Finder would, then update and relaunch it on a clean CI account."""
import argparse
import hashlib
import json
import os
import plistlib
from pathlib import Path
import shutil
import signal
import subprocess
import tempfile
import time


def await_helper_window(helper, marker):
    deadline = time.monotonic() + 20
    while not marker.exists():
        if helper.poll() is not None:
            raise RuntimeError(f"The helper exited with status {helper.returncode} before opening its progress window")
        if time.monotonic() >= deadline:
            raise TimeoutError("The helper did not acknowledge its progress window within 20 seconds")
        time.sleep(0.05)
    marker.unlink()


def update_editor(app, dmg):
    directory = app.parent
    original_inode = app.stat().st_ino
    with tempfile.TemporaryDirectory(prefix=".mcskin3d-update-", dir=directory) as job:
        job = Path(job)
        helper_app = job / "helper.app"
        subprocess.run(["/usr/bin/ditto", app, helper_app], check=True)
        subprocess.run(["/usr/bin/codesign", "--verify", "--strict", helper_app], check=True)
        helper = helper_app / "Contents/MacOS/ae-skin-3d"
        shutil.copyfile(dmg, job / "download")
        with dmg.open("rb") as release:
            digest = hashlib.file_digest(release, "sha256").hexdigest()
        args = [helper, "--mcskin-apply-update", app.name, digest, dmg.name]
        ready = job / "window-ready"
        # Closing without the install byte cancels even when the editor exits.
        with subprocess.Popen(args, cwd=directory, stdin=subprocess.PIPE) as canceled:
            try:
                await_helper_window(canceled, ready)
                canceled.stdin.close()
                assert canceled.wait(timeout=30) == 0
            finally:
                if canceled.poll() is None:
                    canceled.kill()
        assert app.stat().st_ino == original_inode
        with subprocess.Popen(args, cwd=directory, stdin=subprocess.PIPE,
                              start_new_session=True) as updater:
            try:
                await_helper_window(updater, ready)
                # Keep stdin open, just as the editor does before exiting. The helper
                # must have a visible window while its installer waits for EOF.
                subprocess.run(["/usr/bin/swift", "-", str(updater.pid)], input="""
import Foundation
import CoreGraphics
let pid = Int(CommandLine.arguments[1])!
let deadline = Date().addingTimeInterval(20)
while true {
    let windows = CGWindowListCopyWindowInfo(.optionOnScreenOnly, kCGNullWindowID)
        as? [[String: Any]] ?? []
    if windows.contains(where: { ($0[kCGWindowOwnerPID as String] as? Int) == pid
        && ($0[kCGWindowLayer as String] as? Int) == 0 }) { break }
    precondition(Date() < deadline, "The updater did not show a progress window")
    Thread.sleep(forTimeInterval: 0.1)
}
""", text=True, check=True, timeout=90)
                assert app.stat().st_ino == original_inode
                updater.stdin.write(b"\x01")
                updater.stdin.close()
                assert updater.wait(timeout=180) == 0, "The updater failed"
                assert app.stat().st_ino != original_inode, "The installed bundle was not replaced"
                # The new editor cleans up only after opening its editable window.
                deadline = time.monotonic() + 15
                while job.exists():
                    if time.monotonic() > deadline:
                        raise TimeoutError("The updated editor did not finish startup and cleanup")
                    time.sleep(0.1)
            finally:
                # Both the helper and the relaunched editor belong to this test.
                try:
                    os.killpg(updater.pid, signal.SIGTERM)
                except ProcessLookupError:
                    pass


def verify(dmg, signed):
    if signed:
        subprocess.run(["xcrun", "stapler", "validate", dmg], check=True)
        subprocess.run(["/usr/sbin/spctl", "--assess", "--type", "open", "--context",
                        "context:primary-signature", dmg], check=True)
    with tempfile.TemporaryDirectory() as scratch:
        directory = Path(scratch).resolve()
        volume = directory / "volume"
        volume.mkdir()
        subprocess.run(["/usr/bin/hdiutil", "verify", dmg], check=True)
        subprocess.run(["/usr/bin/hdiutil", "attach", "-readonly", "-nobrowse",
                        "-mountpoint", volume, dmg], check=True)
        app = directory / "MCSkin3D.app"
        try:
            items = {p.name for p in volume.iterdir() if not p.name.startswith(".")}
            assert items == {"Applications", app.name}, items
            assert (volume / "Applications").readlink() == Path("/Applications")
            subprocess.run(["/usr/bin/ditto", volume / app.name, app], check=True)
        finally:
            subprocess.run(["/usr/bin/hdiutil", "detach", volume], check=True)

        binary = app / "Contents/MacOS/ae-skin-3d"
        assert (app / "Contents/_CodeSignature/CodeResources").is_file()
        resources = app / "Contents/Resources"
        assert {p.name for p in resources.iterdir()} == {"MCSkin3D.icns", "en.lproj"}
        metadata = plistlib.loads((app / "Contents/Info.plist").read_bytes())
        assert metadata["CFBundleIdentifier"] == "org.furryllc.aeskin3d"
        assert metadata["CFBundleName"] == "AE Skin 3D"
        assert metadata["CFBundleDisplayName"] == app.stem
        assert (resources / metadata["CFBundleIconFile"]).stat().st_size > 0
        strings = plistlib.loads((resources / "en.lproj/InfoPlist.strings").read_bytes())
        assert strings["CFBundleDisplayName"] == "AE Skin 3D"
        finder_name = subprocess.check_output([
            "/usr/bin/osascript", "-l", "JavaScript", "-e",
            "ObjC.import('Foundation'); function run(argv) {"
            "return ObjC.unwrap($.NSFileManager.defaultManager.displayNameAtPath(argv[0]));}",
            str(app),
        ], text=True).strip()
        assert finder_name.removesuffix(".app") == "AE Skin 3D", finder_name
        subprocess.run(["/usr/bin/codesign", "--verify", "--strict", "--verbose=2", app], check=True)
        if signed:
            subprocess.run(["xcrun", "stapler", "validate", app], check=True)
            subprocess.run(["/usr/sbin/spctl", "--assess", "--type", "execute", app], check=True)
        subprocess.run(["/usr/bin/lipo", binary, "-verify_arch", "arm64"], check=True)

        # Linux CI exercises the first-run chooser. Here we launch the installed app
        # with an empty, previously selected library. Never overwrite a real profile.
        profile = directory / "profile"
        profile.mkdir()
        skins = directory / "My Skins"
        skins.mkdir()
        (profile / "settings.json").write_text(json.dumps({
            "skin_directories": [str(skins)], "auto_update": False,
        }))
        app_data = Path.home() / "Library/Application Support/org.MCSkin3D.MCSkin3D"
        app_data.symlink_to(profile, target_is_directory=True)
        try:
            update_editor(app, dmg)
            assert not list(skins.iterdir()), "The app added files to an empty skin folder"
        finally:
            app_data.unlink()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("dmg", type=Path)
    parser.add_argument("--signed", action="store_true", help="require a notarized distribution")
    args = parser.parse_args()
    verify(args.dmg.resolve(), args.signed)
