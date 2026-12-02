"""Choose library folders, restart, then paint, rename, save and undo in isolated X11."""
import json
import os
from pathlib import Path
import sqlite3
import subprocess
import sys
import tempfile
import time

from PIL import Image, PngImagePlugin


def wait_for(probe, description):
    deadline = time.monotonic() + 30
    while time.monotonic() < deadline:
        result = probe()
        if result:
            return result
        time.sleep(0.1)
    raise AssertionError(f"Timed out waiting for {description}")


def xdotool(*args, check=True):
    return subprocess.run(
        ["xdotool", *args], check=check, text=True, stdout=subprocess.PIPE
    ).stdout.strip()


def choose_library(binary, env, folders, settings):
    def visible(title, pid=None):
        args = ["search", "--onlyvisible", "--all"]
        if pid is not None:
            args.extend(["--pid", str(pid)])
        return xdotool(*args, "--name", title, check=False).splitlines()

    with subprocess.Popen([binary], env=env) as app:
        try:
            setup = wait_for(lambda: visible("^Choose skin folders$", app.pid), "library setup")[0]
            geometry = dict(line.split("=") for line in
                            xdotool("getwindowgeometry", "--shell", setup).splitlines())

            # Let first-run setup settle before pressing its Add folders button.
            time.sleep(1)
            assert not visible("^Open Folder$"), "picker appeared before user interaction"

            def open_picker():
                if opened := visible("^Open Folder$"):
                    return opened[0]
                xdotool("windowfocus", setup, "mousemove", "--window", setup,
                        str(int(geometry["WIDTH"]) // 7), str(int(geometry["HEIGHT"]) * 9 // 10),
                        "click", "1")

            dialog = wait_for(open_picker, "the native folder picker")
            xdotool("windowfocus", dialog, "key", "Escape")
            wait_for(lambda: not visible("^Open Folder$"), "the cancelled picker to close")
            assert not settings.exists()

            for folder in folders:
                dialog = wait_for(open_picker, "the reopened folder picker")
                # Leave GTK's Recent view so it accepts an absolute location.
                xdotool("windowfocus", dialog, "key", "--delay", "200", "alt+Home", "ctrl+l")
                xdotool("type", "--clearmodifiers", "--delay", "3", str(folder))
                xdotool("key", "Return")
                # Some GTK versions first navigate into the typed directory.
                time.sleep(0.5)
                if dialog in visible("^Open Folder$"):
                    xdotool("windowfocus", dialog, "key", "Return")
                wait_for(lambda: not visible("^Open Folder$"), "the selected folder")
                assert not settings.exists()

            # Activate Open editor after both selections have returned to the setup window.
            def editor_open():
                if opened := visible("^AE Skin 3D$", app.pid):
                    return opened[0]
                if visible("^Choose skin folders$", app.pid):
                    xdotool("windowfocus", setup, "mousemove", "--window", setup,
                            str(int(geometry["WIDTH"]) * 6 // 7),
                            str(int(geometry["HEIGHT"]) * 9 // 10), "click", "1")

            wait_for(editor_open, "the empty editor")
            assert json.loads(settings.read_text())["skin_directories"] == [str(p) for p in folders]
            assert all(not list(folder.iterdir()) for folder in folders)
        finally:
            app.terminate()
            app.wait(timeout=15)


def verify(binary, profile):
    data = profile / "data" / "mcskin3d"
    settings = profile / "config" / "mcskin3d" / "settings.json"
    empty = profile / "Blank library"
    empty.mkdir()
    skins = profile / "My skin library"
    skins.mkdir()
    env = dict(os.environ, XDG_CONFIG_HOME=str(settings.parent.parent), XDG_DATA_HOME=str(data.parent))
    env.pop("WAYLAND_DISPLAY", None)
    choose_library(binary, env, [empty, skins], settings)
    assert not (data / "Skins").exists()

    original = skins / "Hero.png"
    moved = skins / "Renamed.png"
    fixture = Path(__file__).resolve().parents[1] / "crates/library/assets/Steve.png"
    with Image.open(fixture) as image:
        tags = PngImagePlugin.PngInfo()
        tags.add_text("Model", "Players/Alex")
        tags.add_text("ModelChecked", "1")
        image.save(original, pnginfo=tags)
        before = image.convert("RGBA").tobytes()

    preferences = json.loads(settings.read_text())
    preferences.update(auto_update=False, grass=False)
    settings.write_text(json.dumps(preferences))
    with subprocess.Popen([binary], env=env) as app:
        try:
            window = wait_for(
                lambda: xdotool("search", "--onlyvisible", "--all", "--pid", str(app.pid),
                                "--name", "Hero.png", check=False),
                "the editable window",
            ).splitlines()[0]
            xdotool("windowfocus", window)
            geometry = dict(line.split("=") for line in
                            xdotool("getwindowgeometry", "--shell", window).splitlines())
            # The default left panel is 260 logical pixels wide. Aim at the player's torso.
            x = str((int(geometry["WIDTH"]) + 260) // 2)
            y = str(int(geometry["HEIGHT"]) * 54 // 100)
            xdotool("key", "p")

            def paint():
                xdotool("mousemove", "--window", window, x, y, "click", "1")
                return "•" in xdotool("getwindowname", window)

            wait_for(paint, "a painted texel")
            original.rename(moved)
            wait_for(lambda: "Renamed.png" in xdotool("getwindowname", window), "external rename")
            xdotool("key", "ctrl+s")

            def pixels():
                with Image.open(moved) as image:
                    return image.convert("RGBA").tobytes()

            wait_for(lambda: pixels() != before, "painting saved at the new path")
            assert not original.exists()
            with Image.open(moved) as image:
                assert "Model" not in image.info and "ModelChecked" not in image.info
            with sqlite3.connect(f"file:{data / 'library.sqlite3'}?mode=ro", uri=True) as db:
                rows = db.execute("SELECT model FROM skin WHERE path=?", (os.fsencode(moved),))
                models = list(rows)
                assert models == [("Players/Alex",)], models
            xdotool("key", "ctrl+z", "key", "ctrl+s")
            wait_for(lambda: pixels() == before, "undo to restore the original RGBA pixels")
        finally:
            app.terminate()
            app.wait(timeout=15)


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as directory:
        verify(Path(sys.argv[1]).resolve(), Path(directory))
