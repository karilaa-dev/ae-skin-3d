"""Run the editor's rename, paint, save and undo workflow in an isolated X11 session."""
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


def verify(binary, profile):
    data = profile / "data" / "mcskin3d"
    skins = data / "Skins"
    skins.mkdir(parents=True)
    original = skins / "Hero.png"
    moved = skins / "Renamed.png"
    fixture = Path(__file__).resolve().parents[1] / "crates/library/assets/Steve.png"
    with Image.open(fixture) as image:
        tags = PngImagePlugin.PngInfo()
        tags.add_text("Model", "Players/Alex")
        tags.add_text("ModelChecked", "1")
        image.save(original, pnginfo=tags)
        before = image.convert("RGBA").tobytes()

    config = profile / "config" / "mcskin3d"
    config.mkdir(parents=True)
    (config / "settings.json").write_text(json.dumps({"auto_update": False, "grass": False}))
    env = dict(os.environ, XDG_CONFIG_HOME=str(config.parent), XDG_DATA_HOME=str(data.parent))
    env.pop("WAYLAND_DISPLAY", None)
    with subprocess.Popen([binary, original], env=env) as app:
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
