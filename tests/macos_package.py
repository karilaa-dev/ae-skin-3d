"""Check a Finder installation, the native Sparkle controller and startup handshake."""
import argparse
import base64
import json
import os
import plistlib
from pathlib import Path
import shutil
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


def launch_editor(app, home):
    directory = app.parent
    env = dict(os.environ, HOME=str(home))
    for name in ("DYLD_LIBRARY_PATH", "DYLD_FRAMEWORK_PATH", "AE_SKIN_ASSETS"):
        env.pop(name, None)
    job = directory / f".mcskin3d-update-{os.getpid()}-{time.time_ns()}"
    job.mkdir(mode=0o700)
    # Legacy launchers wait for the first editable window. The controller
    # starts before this marker, without an automatic check on this profile.
    (job / "helper").touch()
    env["MCSKIN3D_UPDATE_JOB"] = str(job)
    with subprocess.Popen([app / "Contents/MacOS/ae-skin-3d"], cwd=directory, env=env) as editor:
        try:
            await_window(editor, job / "started")
            loaded = subprocess.check_output(["/usr/sbin/lsof", "-Fn", "-p", str(editor.pid)], text=True)
            assert "/Sparkle.framework/Versions/B/Sparkle" in loaded
            assert editor.poll() is None
        finally:
            if editor.poll() is None:
                editor.terminate()
                try:
                    editor.wait(timeout=10)
                except subprocess.TimeoutExpired:
                    editor.kill()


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
        framework = app / "Contents/Frameworks/Sparkle.framework"
        assert (framework / "Versions/Current").readlink() == Path("B")
        for path in app.rglob("*"):
            if path.is_symlink():
                assert path.is_relative_to(framework) and path.resolve(strict=True).is_relative_to(framework)
        assert (resources / "Sparkle-LICENSE.txt").is_file()
        for name in ("Sparkle", "Autoupdate", "Updater.app", "XPCServices/Downloader.xpc", "XPCServices/Installer.xpc"):
            target = framework / "Versions/B" / name
            subprocess.run(["codesign", "--verify", "--strict", target], check=True)
            if signed:
                details = subprocess.check_output(["codesign", "-dv", target], stderr=subprocess.STDOUT)
                assert b"TeamIdentifier=2N5KR68546" in details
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
        assert metadata["CFBundleVersion"].isdigit()
        assert metadata["SUFeedURL"] == "https://github.com/karilaa-dev/ae-skin-3d/releases/latest/download/appcast.xml"
        assert len(base64.b64decode(metadata["SUPublicEDKey"], validate=True)) == 32
        if signed:
            assert metadata["SUPublicEDKey"] == os.environ["SPARKLE_PUBLIC_KEY"]
        for name in ("SURequireSignedFeed", "SURequireFeedBundleIdentifier", "SUVerifyUpdateBeforeExtraction"):
            assert metadata[name] is True
        for name in ("SUEnableAutomaticChecks", "SUAllowsAutomaticUpdates", "SUAllowsPackageUpdates"):
            assert metadata[name] is False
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
        launch_editor(app, home)
        assert not list(skins.iterdir()), "The app added files to an empty skin folder"


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("dmg", type=Path)
    parser.add_argument("--signed", action="store_true", help="require a notarized distribution")
    args = parser.parse_args()
    verify(args.dmg.resolve(), args.signed)
