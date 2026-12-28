"""Copy the app as Finder would, then update and relaunch it with a fresh profile."""
import argparse
import hashlib
import json
import os
import plistlib
from pathlib import Path
import shutil
import signal
import struct
import subprocess
import tempfile
import time


def verify_icon(icon, directory):
    # Preview can decode standalone PNG chunks that Finder renders as noise.
    # Check the installed bundle using the system's icon family decoder.
    assert icon.name == "MCSkin3D.icns", "The updater requires this icon path"
    iconset = directory / "decoded.iconset"
    subprocess.run(["/usr/bin/iconutil", "-c", "iconset", "-o", iconset, icon], check=True)
    for points in (16, 32, 128, 256, 512):
        for scale, suffix in ((1, ""), (2, "@2x")):
            path = iconset / f"icon_{points}x{points}{suffix}.png"
            image = path.read_bytes()
            assert image.startswith(b"\x89PNG\r\n\x1a\n"), path
            assert struct.unpack_from(">II", image, 16) == (points * scale,) * 2, path


def await_window(process, marker):
    deadline = time.monotonic() + 20
    while not marker.exists():
        if process.poll() is not None:
            raise RuntimeError(f"Process exited with status {process.returncode} before writing {marker.name}")
        if time.monotonic() >= deadline:
            raise TimeoutError(f"Timed out waiting for {marker.name} after 20 seconds")
        time.sleep(0.05)


def update_editor(app, dmg, home, signed):
    directory = app.parent
    original_inode = app.stat().st_ino
    env = dict(os.environ, HOME=str(home))
    for name in ("DYLD_LIBRARY_PATH", "DYLD_FRAMEWORK_PATH", "AE_SKIN_ASSETS", "MCSKIN3D_UPDATE_JOB"):
        env.pop(name, None)
    job = directory / f".mcskin3d-update-{os.getpid()}-{time.time_ns()}"
    job.mkdir(mode=0o700)
    try:
        # Compile before the helper starts its 20-second authorization timer.
        probe = directory / "check-window"
        subprocess.run(["/usr/bin/swiftc", "-", "-o", probe], input="""
import Foundation
import CoreGraphics
let pid = Int(CommandLine.arguments[1])!
let deadline = Date().addingTimeInterval(10)
while true {
    let windows = CGWindowListCopyWindowInfo(.optionOnScreenOnly, kCGNullWindowID)
        as? [[String: Any]] ?? []
    if windows.contains(where: { ($0[kCGWindowOwnerPID as String] as? Int) == pid
        && ($0[kCGWindowLayer as String] as? Int) == 0 }) { break }
    precondition(Date() < deadline, "The updater did not show a progress window")
    Thread.sleep(forTimeInterval: 0.1)
}
""", text=True, check=True, timeout=120)
        helper_app = job / "helper.app"
        subprocess.run(["/usr/bin/ditto", app, helper_app], check=True)
        subprocess.run(["/usr/bin/codesign", "--verify", "--strict", helper_app], check=True)
        if not signed:
            # An ad hoc build cannot install itself. Still exercise its first
            # editable window using the post-update startup handshake.
            with subprocess.Popen([app / "Contents/MacOS/ae-skin-3d"], cwd=directory,
                                  env=dict(env, MCSKIN3D_UPDATE_JOB=str(job))) as editor:
                try:
                    await_window(editor, job / "started")
                finally:
                    if editor.poll() is None:
                        editor.terminate()
                        try:
                            editor.wait(timeout=10)
                        except subprocess.TimeoutExpired:
                            editor.kill()
            (job / "started").unlink()
        helper = helper_app / "Contents/MacOS/ae-skin-3d"
        shutil.copyfile(dmg, job / "download")
        with dmg.open("rb") as release:
            digest = hashlib.file_digest(release, "sha256").hexdigest()
        args = [helper, "--mcskin-apply-update", app.name, digest, "ae-skin-3d-macos-aarch64.dmg"]
        ready = job / "helper-ready"
        # A helper must time out without touching the app if the editor dies
        # before it authorizes the install.
        with subprocess.Popen(args, cwd=directory, env=env) as canceled:
            try:
                await_window(canceled, ready)
                assert canceled.wait(timeout=45) == 0
            finally:
                if canceled.poll() is None:
                    canceled.kill()
        assert app.stat().st_ino == original_inode
        ready.unlink()
        with subprocess.Popen(args, cwd=directory, env=env, stderr=subprocess.PIPE,
                              start_new_session=True) as updater:
            try:
                await_window(updater, ready)
                # Check that progress is visible while the editor still owns the install.
                subprocess.run([probe, str(updater.pid)], check=True, timeout=15)
                assert app.stat().st_ino == original_inode
                (job / "commit").touch(exist_ok=False)
                _, stderr = updater.communicate(timeout=180)
                if not signed:
                    # Even a correctly sealed app with the right bundle ID
                    # and release digest must pass our Developer ID requirement.
                    assert updater.returncode == 1, stderr
                    assert b"Verifying the update publisher failed" in stderr, stderr
                    assert app.stat().st_ino == original_inode
                    assert not (job / "previous.app").exists()
                    return
                assert updater.returncode == 0, stderr
                assert app.stat().st_ino != original_inode, "The installed bundle was not replaced"
                # The new editor cleans up only after opening its editable window.
                deadline = time.monotonic() + 15
                while job.exists():
                    if time.monotonic() > deadline:
                        raise TimeoutError("The updated editor did not finish startup and cleanup")
                    time.sleep(0.1)
            finally:
                # The relaunched editor is detached from the helper's process group.
                try:
                    os.killpg(updater.pid, signal.SIGTERM)
                except ProcessLookupError:
                    pass
    finally:
        binary = app / "Contents/MacOS/ae-skin-3d"
        for line in subprocess.check_output(["ps", "-ax", "-o", "pid=,command="], text=True).splitlines():
            pid, _, command = line.strip().partition(" ")
            if command.strip() == str(binary):
                try:
                    os.kill(int(pid), signal.SIGTERM)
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
        assert not any(path.is_symlink() for path in app.rglob("*")), "Legacy installers reject links"
        for path in ("assets/Models/Players/Steve.xml", "assets/Steve.png", "assets/shaders/preview.vert.metal",
                     "assets/shaders/terrain.vert.metal", "assets/shaders/terrain.frag.metal",
                     "packaging/ae-skin-3d.png", "LICENSE"):
            assert (resources / path).stat().st_size > 0, path
        subprocess.run(["/usr/bin/swift", Path(__file__).with_name("metal_terrain.swift"),
                        resources / "assets/shaders"], check=True, timeout=180)
        for target in [binary, *(app / "Contents/Frameworks").glob("*.dylib")]:
            deps = subprocess.check_output(["otool", "-L", target], text=True)
            assert "/opt/homebrew/" not in deps and ".xcframework" not in deps
            assert "SDL3.framework" not in deps and "SDL3_ttf.framework" not in deps
            if target == binary:
                for name in ("SDL3", "SDL3_ttf"):
                    assert f"@loader_path/../Frameworks/lib{name}.dylib" in deps
            elif target.name == "libSDL3_ttf.dylib":
                assert "@loader_path/libSDL3.dylib" in deps
            subprocess.run(["/usr/bin/lipo", target, "-verify_arch", "arm64"], check=True)
        metadata = plistlib.loads((app / "Contents/Info.plist").read_bytes())
        assert metadata["NSHighResolutionCapable"] is True
        assert metadata["CFBundleIdentifier"] == "org.furryllc.aeskin3d"
        assert metadata["CFBundleName"] == "AE Skin 3D"
        assert metadata["CFBundleDisplayName"] == app.stem
        verify_icon(resources / metadata["CFBundleIconFile"], directory)
        subprocess.run(["/usr/bin/swift", Path(__file__).with_name("macos_icon.swift"), app],
                       check=True, timeout=120)
        strings = plistlib.loads((resources / "en.lproj/InfoPlist.strings").read_bytes())
        assert strings["CFBundleDisplayName"] == "AE Skin 3D"
        finder_name = subprocess.check_output([
            "/usr/bin/osascript", "-l", "JavaScript", "-e",
            "ObjC.import('Foundation'); function run(argv) {"
            "return ObjC.unwrap($.NSFileManager.defaultManager.displayNameAtPath(argv[0]));}",
            str(app),
        ], text=True).strip()
        assert finder_name.removesuffix(".app") == "AE Skin 3D", finder_name
        subprocess.run(["/usr/bin/codesign", "--verify", "--deep", "--strict", "--verbose=2", app], check=True)
        if signed:
            subprocess.run(["xcrun", "stapler", "validate", app], check=True)
            subprocess.run(["/usr/sbin/spctl", "--assess", "--type", "execute", app], check=True)

        # Linux CI exercises the first-run chooser. Here we launch the installed app
        # with an empty, previously selected library. Never overwrite a real profile.
        home = directory / "home"
        profile = home / "Library/Application Support/org.MCSkin3D.MCSkin3D"
        profile.mkdir(parents=True)
        skins = directory / "My Skins"
        skins.mkdir()
        (profile / "settings.json").write_text(json.dumps({
            "skin_directories": [str(skins)], "auto_update": False,
        }))
        update_editor(app, dmg, home, signed)
        assert not list(skins.iterdir()), "The app added files to an empty skin folder"


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("dmg", type=Path)
    parser.add_argument("--signed", action="store_true", help="require a notarized distribution")
    args = parser.parse_args()
    verify(args.dmg.resolve(), args.signed)
