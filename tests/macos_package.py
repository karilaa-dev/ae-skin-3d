"""Mount the DMG, copy the app as Finder would, and open it on a clean CI account."""
import argparse
import json
import os
import plistlib
from pathlib import Path
import subprocess
import tempfile
import time


def launch_editor(binary, directory):
    # The updater receives this acknowledgement after the editable window opens.
    with tempfile.TemporaryDirectory(prefix=".mcskin3d-update-", dir=directory) as job:
        job = Path(job)
        env = dict(os.environ, MCSKIN3D_UPDATE_JOB=str(job))
        with subprocess.Popen([binary], cwd=directory, env=env) as app:
            try:
                deadline = time.monotonic() + 60
                while not (job / "started").exists():
                    error = job / "startup-error"
                    if error.exists():
                        raise RuntimeError(error.read_text())
                    if app.poll() is not None:
                        raise RuntimeError(f"The packaged editor exited with status {app.returncode}")
                    if time.monotonic() >= deadline:
                        raise TimeoutError("The packaged editor did not open its window")
                    time.sleep(0.2)
            finally:
                if app.poll() is None:
                    app.terminate()
                    try:
                        app.wait(timeout=5)
                    except subprocess.TimeoutExpired:
                        app.kill()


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
            launch_editor(binary, directory)
            assert not list(skins.iterdir()), "The app added files to an empty skin folder"
        finally:
            app_data.unlink()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("dmg", type=Path)
    parser.add_argument("--signed", action="store_true", help="require a notarized distribution")
    args = parser.parse_args()
    verify(args.dmg.resolve(), args.signed)
