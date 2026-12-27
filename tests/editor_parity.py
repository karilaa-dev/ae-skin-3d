"""Exercise the desktop editor layout and interactions under an isolated X11 display.

Pass the executable path as the only argument. Use a display at least 1170 × 775,
a scale of 1 and the same Pillow and xdotool setup as linux_desktop.py.
Install xclip to also verify the clipboard PNG from hybrid view.
"""

from contextlib import contextmanager
from io import BytesIO
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import time

from PIL import Image, ImageGrab, PngImagePlugin

from linux_desktop import first_window, verify_window_icon, wait_for, xdotool


ROOT = Path(__file__).resolve().parents[1]
SKY = (135, 206, 235)
BUTTON = (71, 71, 71)


class Editor:
    def __init__(self, window, folder):
        self.window = window
        self.folder = folder
        geom = dict(line.split("=") for line in
                    xdotool("getwindowgeometry", "--shell", window).splitlines())
        self.origin = (int(geom["X"]), int(geom["Y"]))

    def click(self, x, y, button=1):
        xdotool("mousemove", "--window", self.window, str(x), str(y), "click", str(button))

    def drag(self, start, end, button=1):
        self.move(*start)
        xdotool("mousedown", str(button))
        try:
            time.sleep(0.075)
            self.move(*end)
            time.sleep(0.15)
        finally:
            xdotool("mouseup", str(button))

    def move(self, x, y):
        xdotool("mousemove", "--window", self.window, str(x), str(y))

    def image(self, x, y, w=1, h=1):
        x += self.origin[0]
        y += self.origin[1]
        return ImageGrab.grab(bbox=(x, y, x + w, y + h)).convert("RGB")

    def color(self, x, y, rgb, tolerance=3):
        actual = self.image(x, y).getpixel((0, 0))
        return all(abs(v - expected) <= tolerance for v, expected in zip(actual, rgb))

    def expect(self, x, y, rgb, description):
        wait_for(lambda: self.color(x, y, rgb), description)

    def scenes(self):
        self.click(164, 15)
        self.click(201, 46)
        self.expect(142, 223, (248, 248, 248), "scene list in place of editor panels")


@contextmanager
def editor(binary, *, two_libraries=False, prepare=None, launch_files=(), **preferences):
    with tempfile.TemporaryDirectory() as scratch:
        profile = Path(scratch)
        folder = profile / "My Skins"
        folder.mkdir()
        roots = [str(folder)]
        if two_libraries:
            other = profile / "Other Skins"
            (other / "Nested").mkdir(parents=True)
            roots.append(str(other))
        config = profile / "config" / "mcskin3d" / "settings.json"
        config.parent.mkdir(parents=True)
        config.write_text(json.dumps({
            "skin_directories": roots, "auto_update": False,
            "theme": "light", **preferences,
        }))
        env = dict(os.environ, XDG_CONFIG_HOME=str(profile / "config"),
                   XDG_DATA_HOME=str(profile / "data"), XDG_CACHE_HOME=str(profile / "cache"),
                   SDL_VIDEODRIVER="x11")
        env.pop("WAYLAND_DISPLAY", None)
        tags = PngImagePlugin.PngInfo()
        tags.add_text("Model", "Players/Steve")
        tags.add_text("ModelChecked", "1")
        with Image.open(ROOT / "assets/Steve.png") as source:
            for name in ("Hero", "Knight", "Ranger"):
                source.save(folder / f"{name}.png", pnginfo=tags)
            if two_libraries:
                rgba = source.convert("RGBA")
                rgba.convert("LA").convert("RGBA").save(other / "Wolf.png", pnginfo=tags)
                red, green, blue, alpha = rgba.split()
                Image.merge("RGBA", (blue, green, red, alpha)).save(
                    other / "Nested/Fox.png", pnginfo=tags)
        initial = prepare(folder) if prepare else "Hero.png"
        with subprocess.Popen([binary, *launch_files], env=env) as app:
            try:
                win = first_window(app.pid)
                wait_for(lambda: xdotool("getwindowname", win) == f"{initial} — AE Skin 3D",
                         "initial skin")
                xdotool("windowsize", "--sync", win, "1170", "775",
                        "windowmove", win, "0", "0", "windowfocus", win)
                yield Editor(win, folder)
            finally:
                app.terminate()
                try:
                    app.wait(timeout=15)
                except subprocess.TimeoutExpired:
                    # Do not leave Popen waiting forever on a save prompt
                    # when a test failed halfway through a stroke.
                    app.kill()
                    raise


def verify_viewport(binary):
    with editor(binary, infinite_mouse=False) as app:
        app.expect(314, 155, SKY, "top of editor viewport")
        app.expect(707, 432, (0, 124, 124), "default front view")
        assert app.color(710, 740, (103, 166, 55))
        assert app.color(141, 223, (255, 255, 255))
        assert not app.color(256, 200, SKY)
        assert not app.color(314, 148, SKY)
        # Orbit without changing a pixel in the explorer or the saved texture.
        chrome = app.image(4, 42, 243, 687).tobytes()
        skin = app.folder / "Hero.png"
        before = skin.read_bytes()
        initial = app.image(620, 302, 183, 258).tobytes()
        app.drag((725, 412), (893, 452))
        wait_for(lambda: app.image(620, 302, 183, 258).tobytes() != initial, "camera rotation")
        assert chrome == app.image(4, 42, 243, 687).tobytes()
        assert skin.read_bytes() == before
        rotated = app.image(620, 302, 183, 258).tobytes()
        app.scenes()
        xdotool("mousemove", "--window", app.window, "725", "420",
                "click", "--repeat", "2", "--delay", "85", "1")
        xdotool("key", "Escape")
        wait_for(lambda: app.image(620, 302, 183, 258).tobytes() == rotated,
                 "catalog preview reset preserves the editor camera")
        app.click(1109, 722)
        app.expect(707, 432, (0, 124, 124), "camera reset")
        app.scenes()
        app.click(75, 174)
        app.expect(300, 200, (221, 233, 255), "Superflat sky")
        app.click(75, 208)
        wait_for(lambda: app.image(300, 200).getpixel((0, 0))[1] < 100, "plains foliage")
        xdotool("key", "Escape")
        app.expect(141, 223, (255, 255, 255), "return to the editor")
        assert not app.color(314, 155, SKY), "selected scene was lost on exit"


def verify_camera(binary):
    with editor(binary, infinite_mouse=True) as app:
        app.expect(707, 432, (0, 124, 124), "camera preview")

        def model():
            return app.image(622, 295, 185, 305).tobytes()

        front = model()
        # A click snaps in place. Moving off the same face before release
        # must orbit from the initial drag position instead.
        app.drag((1110, 214), (950, 214))
        wait_for(lambda: model() != front, "view cube drag")
        app.click(1109, 722)
        wait_for(lambda: model() == front, "original front view")
        app.click(1137, 214)
        wait_for(lambda: model() != front, "snap to a cube edge")
        app.click(1109, 722)
        wait_for(lambda: model() == front, "reset snap")
        app.expect(715, 280, SKY, "sky above the head")
        app.drag((708, 438), (708, 282), button=3)
        wait_for(lambda: not app.color(715, 280, SKY), "right drag zoom in Camera mode")
        app.click(1109, 722)
        wait_for(lambda: model() == front, "reset zoom")
        app.move(715, 433)
        xdotool("mousedown", "1")
        try:
            app.move(1168, 433)
            time.sleep(0.24)
            edge = model()
            wait_for(lambda: model() != edge, "continuing an orbit at the edge")
        finally:
            xdotool("mouseup", "1")
        time.sleep(0.32)
        stopped = model()
        time.sleep(0.18)
        assert model() == stopped, "camera continued after the mouse was released"


def copy_view(app):
    def read_png():
        result = subprocess.run(
            ["xclip", "-selection", "clipboard", "-o", "-t", "image/png"],
            capture_output=True, timeout=5,
        )
        if result.returncode == 0 and result.stdout.startswith(b"\x89PNG"):
            with Image.open(BytesIO(result.stdout)) as image:
                return image.convert("RGB")

    xdotool("windowfocus", app.window, "key", "ctrl+b")
    return wait_for(read_png, "hybrid screenshot in clipboard")


def verify_split(binary):
    with editor(binary, view_mode="hybrid", preview_side="top", infinite_mouse=False) as app:
        line = (229, 229, 229)
        app.expect(405, 227, SKY, "top of 3D preview")
        verify_window_icon(app.window)
        app.expect(330, 447, line, "first row of divider")
        app.expect(330, 453, line, "last row of divider")
        app.expect(410, 500, (80, 80, 80), "checkerboard")
        if shutil.which("xclip"):
            # The previous scenario leaves the pointer on the far edge. Let
            # the X11 focus and resize events settle before copying a frame.
            app.move(112, 49)
            time.sleep(0.2)
            preview = copy_view(app)
            assert preview.size == (911, 590)
            assert preview.getpixel((25, 1)) == SKY
            assert min(preview.getpixel((865, 44))) > 238, "missing view cube"
            assert preview.getpixel((33, 295)) == (127, 127, 127), "splitter leaked into capture"
            # Both pane sizes are odd. The middle texture boundary lies on a
            # pixel center and the guide belongs on the next screen column.
            assert preview.getpixel((455, 421)) == (0, 175, 175)
            assert preview.getpixel((456, 421)) == (255, 255, 255)
            assert preview.getpixel((420, 442)) == (127, 127, 127)

        # Returning to the start of a drag after a round trip through the
        # other pane should leave both the model and sheet where they were.
        app.move(702, 300)
        panes = app.image(623, 210, 178, 497).tobytes()
        xdotool("mousedown", "1")
        try:
            app.move(738, 684)
            time.sleep(0.12)
            app.move(702, 300)
        finally:
            xdotool("mouseup", "1")
        time.sleep(0.15)
        assert app.image(623, 210, 178, 497).tobytes() == panes, "drag across the divider jumped"

        app.drag((350, 450), (350, 530))
        app.move(350, 385)
        app.expect(330, 530, line, "moved divider")
        app.move(350, 530)
        xdotool("mousedown", "1")
        try:
            app.move(350, 375)
            time.sleep(0.2)
            xdotool("key", "Escape")
        finally:
            xdotool("mouseup", "1")
        app.move(630, 571)
        app.expect(330, 530, line, "cancelled split drag")
        xdotool("mousemove", "--window", app.window, "700", "530",
                "click", "--repeat", "2", "--delay", "85", "1")
        app.move(630, 571)
        app.expect(330, 450, line, "double click to restore a 50:50 split")

        # Both the active segment and its chevron open the layout menu.
        # Move the model to each side, then restore the default from a
        # non-default split. The 3D pane always owns the saved fraction.
        for row, divider, sky in [
            (176, (330, 450), (327, 471)),  # bottom
            (204, (714, 602), (327, 215)),  # left
            (232, (714, 602), (812, 215)),  # right
            (148, (330, 450), (327, 215)),  # top
        ]:
            app.click(838, 90)
            app.click(924, row)
            app.move(105, 46)
            app.expect(*divider, line, "divider after switching sides")
            app.expect(*sky, SKY, "3D pane after switching sides")

        app.drag((350, 450), (350, 526))
        app.move(110, 46)
        app.expect(330, 526, line, "custom split before detaching")
        app.click(860, 90)
        app.click(936, 261)

        def windows():
            return xdotool("search", "--onlyvisible", "--name", "3D preview",
                           check=False).splitlines()

        win = wait_for(windows, "3D preview from Hybrid layout")[0]
        verify_window_icon(win)
        xdotool("windowfocus", win, "key", "Escape")
        wait_for(lambda: not windows(), "preview returned to editor")
        app.expect(330, 526, line, "docking preserves the previous split")
        xdotool("windowfocus", app.window)
        app.click(838, 90)
        app.click(919, 121)
        app.expect(330, 450, line, "Default restores the equal top split")


def verify_fractional_split(binary):
    if not shutil.which("xclip"):
        return
    for zoom, side, size in [(125, "bottom", (846, 649)), (150, "left", (771, 633))]:
        with editor(binary, layout="floating", view_mode="hybrid", preview_side=side,
                    preview_fraction=0.39, interface_zoom=zoom) as app:
            app.move(100, 42)
            app.expect(418, 245 if side == "left" else 537, SKY, "fractional split")
            shot = copy_view(app)
            assert shot.size == size, (side, shot.size, size)
            # Check the sides away from the skin and the guides. At fractional
            # scales a separately rounded divider used to leave a white seam.
            checker = {(127, 127, 127), (80, 80, 80)}
            if side == "bottom":
                assert all(shot.getpixel((5, y)) in checker for y in range(396))
                assert shot.getpixel((5, 396)) == SKY
                assert shot.getpixel((5, 648)) != (255, 255, 255)
            else:
                assert shot.getpixel((299, 5)) == SKY
                assert all(shot.getpixel((x, 5)) in checker for x in range(300, 771))


def verify_detached(binary):
    with editor(binary, infinite_mouse=False) as app:
        app.expect(314, 155, SKY, "editor")
        app.click(225, 14)
        app.click(316, 354)

        def windows():
            return xdotool("search", "--onlyvisible", "--name", "3D preview",
                           check=False).splitlines()

        win = wait_for(windows, "floating 3D preview")[0]
        # Match the normal preview size even on small test displays.
        xdotool("windowsize", "--sync", win, "410", "560", "windowmove", win, "745", "56")
        preview = Editor(win, app.folder)
        preview.expect(205, 260, (0, 113, 113), "shaded shirt")
        preview.expect(205, 134, SKY, "default distance")
        xdotool("windowfocus", app.window, "key", "d")
        time.sleep(0.2)
        xdotool("windowfocus", win)
        preview.click(205, 260)
        app.expect(56, 308, (0, 153, 153), "original shirt color in the primary swatch")
        xdotool("keydown", "Shift_L")
        try:
            preview.click(205, 260)
        finally:
            xdotool("keyup", "Shift_L")
        app.expect(180, 308, (0, 153, 153), "secondary eyedropper color")
        preview.drag((205, 340), (205, 195), button=3)
        wait_for(lambda: not preview.color(205, 134, SKY), "right drag zoom")
        xdotool("windowfocus", app.window, "key", "c")
        time.sleep(0.15)
        xdotool("windowfocus", win, "mousemove", "--window", win, "205", "260",
                "click", "--repeat", "2", "--delay", "75", "1")
        preview.expect(205, 134, SKY, "double click to reframe")
        xdotool("key", "Escape")
        wait_for(lambda: not windows(), "closing just the preview")
        app.expect(707, 432, (0, 124, 124), "return to docked view")
        # Temporarily replacing the hand view with two windows must render
        # the whole player in the preview and restore the hand when closed.
        xdotool("windowfocus", app.window)
        app.click(869, 90)
        crosshair = tuple(255 - value for value in SKY)
        app.expect(715, 450, crosshair, "first person before detaching")
        app.click(225, 14)
        app.click(316, 354)
        win = wait_for(windows, "preview from first person")[0]
        xdotool("windowsize", "--sync", win, "410", "560", "windowmove", win, "745", "56")
        Editor(win, app.folder).expect(205, 260, (0, 113, 113), "full model in detached preview")
        xdotool("windowfocus", win, "key", "Escape")
        wait_for(lambda: not windows(), "dock the model again")
        app.expect(715, 450, crosshair, "first person restored after docking")


def verify_resize(binary):
    with editor(binary) as app:
        app.expect(314, 155, SKY, "editor")
        skin = app.folder / "Hero.png"
        with Image.open(skin) as image:
            original = image.convert("RGBA").tobytes()
        app.click(114, 15)
        app.click(177, 204)
        wait_for(lambda: not app.color(314, 155, SKY), "resize dialog")
        xdotool("key", "ctrl+a")
        xdotool("type", "96")
        xdotool("key", "Tab", "ctrl+a")
        xdotool("type", "128")
        app.click(702, 419)
        app.click(702, 483)

        def size():
            with Image.open(skin) as image:
                return image.size

        wait_for(lambda: size() == (96, 128), "resize saved to the PNG")
        with Image.open(skin) as image:
            result = image.convert("RGBA")
            assert result.crop((0, 0, 64, 64)).tobytes() == original
            assert result.getpixel((95, 127))[3] == 0
        xdotool("key", "ctrl+z", "ctrl+s")
        wait_for(lambda: size() == (64, 64), "resize undo")


def verify_gallery(binary):
    with editor(binary) as app:
        app.expect(314, 155, SKY, "editor")
        app.click(176, 50)
        app.expect(300, 200, (246, 246, 246), "gallery cards")
        # Cards use unlit front faces and fill the stage from head to boots.
        app.expect(76, 206, (0, 153, 153), "original shirt color on the card")
        app.expect(74, 245, (107, 107, 107), "full-height gallery figure")
        xdotool("keydown", "Control_L")
        try:
            app.click(63, 229)
            app.click(208, 229)
        finally:
            xdotool("keyup", "Control_L")
        app.expect(551, 720, BUTTON, "selection bar")
        # The selection survives cancelling a drag. The source head should
        # follow the mouse even over the empty space beyond the cards.
        app.move(67, 215)
        xdotool("mousedown", "1")
        try:
            app.move(312, 375)
            wait_for(lambda: app.color(334, 397, (47, 32, 13), 8), "skin thumbnail on a Gallery drag")
            xdotool("key", "Escape")
            app.expect(334, 397, (255, 255, 255), "Gallery drag preview dismissed")
        finally:
            xdotool("mouseup", "1")
        app.click(570, 716)
        app.expect(740, 449, BUTTON, "move dialog")
        app.click(424, 452)
        wait_for(lambda: not app.color(367, 391, (255, 255, 255)), "new folder prompt")
        xdotool("key", "ctrl+a")
        xdotool("type", "Destination")
        xdotool("key", "Return")
        dest = app.folder / "Destination"
        wait_for(dest.is_dir, "nested folder creation")
        app.expect(782, 462, BUTTON, "move dialog with destination selected")
        app.click(732, 464)
        wait_for(lambda: (dest / "Hero.png").is_file() and (dest / "Knight.png").is_file(),
                 "both selected skins moved together")
        assert not (app.folder / "Hero.png").exists()
        assert not (app.folder / "Knight.png").exists()
        assert (app.folder / "Ranger.png").exists()


def verify_folders(binary):
    with editor(binary, two_libraries=True) as app:
        app.expect(314, 155, SKY, "editor")
        app.click(179, 51)
        app.expect(943, 355, (0, 113, 113), "preview in the first library")
        app.click(171, 109)
        app.expect(943, 355, (79, 79, 79), "automatic selection in the second library")
        app.click(64, 247)
        app.expect(943, 355, (113, 113, 0), "nested folder selection")
        app.click(35, 140)
        app.expect(943, 355, (79, 79, 79), "parent folder selection")
        app.click(53, 109)
        app.expect(943, 355, (0, 113, 113), "return to the first library")


def verify_zoomed_sidebar(binary):
    for zoom in (125, 150):
        with editor(binary, interface_zoom=zoom) as app:
            scale = zoom / 100
            selected = (224, 224, 224)
            app.expect(round(126 * scale), round(173 * scale), selected, "initial selected skin")
            # The panel starts after two library rows. The solid swatch
            # must stay black across the joins of its nine rounded slices.
            app.expect(round(200 * scale), round(260 * scale), (0, 0, 0), "secondary swatch")
            fill = app.image(round(152 * scale), round(240 * scale),
                             round(88 * scale), round(42 * scale))
            assert fill.getbbox() is None, f"gap in the solid swatch at {zoom}%"

            # One wheel step brings the next skin into the second row.
            app.move(round(85 * scale), round(173 * scale))
            xdotool("click", "5")
            app.expect(round(126 * scale), round(145 * scale), selected, "selected skin scrolled up")
            app.click(round(85 * scale), round(173 * scale))
            wait_for(lambda: xdotool("getwindowname", app.window).startswith("Knight.png"),
                     f"scroll and open the next skin at {zoom}%")


def verify_responsive(binary):
    with editor(binary, interface_zoom=200) as app:
        app.expect(680, 550, SKY, "viewport below the wrapped toolbar")
        app.expect(680, 530, (255, 255, 255), "third row of tool options")
        # Compare the shading icon as its row moves. Glyph pixels in the
        # adjacent label vary with the installed system font.
        def tool_icon(y):
            return app.image(523, y, 31, 32).tobytes()

        pencil = tool_icon(368)
        xdotool("key", "l")
        wait_for(lambda: tool_icon(368) != pencil, "shading mode")
        shading = tool_icon(368)
        app.move(608, 321)
        xdotool("click", "--repeat", "4", "5")
        wait_for(lambda: tool_icon(268) == shading, "scroll the shading row to the top")
        app.expect(680, 550, SKY, "canvas stays in place")
        xdotool("click", "--repeat", "4", "4")
        wait_for(lambda: tool_icon(368) == shading, "return to the first row")
        xdotool("key", "c")
        xdotool("key", "ctrl+0")
        app.expect(332, 155, SKY, "reset interface zoom")
        app.expect(258, 281, (255, 255, 255), "restored explorer width")
        app.expect(260, 281, SKY, "canvas starts at the original divider")
        xdotool("windowsize", "--sync", app.window, "805", "564")
        app.expect(312, 186, SKY, "two toolbar rows")
        xdotool("key", "l")
        app.expect(312, 244, (255, 255, 255), "wrapped shading options")
        app.expect(312, 258, SKY, "canvas below the shading options")
        xdotool("windowsize", "--sync", app.window, "720", "615")
        app.click(179, 51)
        app.expect(161, 506, (245, 245, 245), "stacked gallery preview")
        app.expect(202, 440, (255, 255, 255), "preview title")
        app.move(658, 353)
        xdotool("click", "--repeat", "5", "5")
        app.expect(202, 440, (245, 245, 245), "scroll to the preview")


def verify_floating(binary):
    with editor(binary, layout="floating", view_mode="hybrid", preview_side="left") as app:
        app.expect(648, 160, (246, 246, 246), "view cube below the floating mode controls")
        app.expect(711, 337, (229, 229, 229), "left split")
        front = app.image(405, 238, 158, 313).tobytes()
        app.click(676, 180)
        wait_for(lambda: app.image(405, 238, 158, 313).tobytes() != front,
                 "snap at the displaced cube edge")
        app.click(726, 96)
        app.expect(714, 150, (255, 255, 255), "layout menu from the floating Hybrid label")
        xdotool("key", "Escape")
        app.expect(711, 337, (229, 229, 229), "layout unchanged after menu dismissal")

    with editor(binary, layout="floating", interface_zoom=200) as app:
        app.expect(850, 311, (138, 101, 84), "view modes clear the model")
        app.expect(908, 379, (0, 124, 124), "floating viewport")
        assert app.color(990, 381, (248, 250, 250)), "lighting control"
        assert app.color(1108, 315, (248, 250, 250)), "display controls"
        xdotool("key", "l")
        app.move(771, 590)
        time.sleep(0.25)
        model = app.image(778, 290, 144, 214).tobytes()
        options = app.image(593, 551, 393, 55).tobytes()
        xdotool("click", "--repeat", "6", "5")
        wait_for(lambda: app.image(593, 551, 393, 55).tobytes() != options,
                 "scroll within the floating options bar")
        assert app.image(778, 290, 144, 214).tobytes() == model, "tool scroll zoomed the model"

        xdotool("windowsize", "--sync", app.window, "700", "470")
        app.expect(372, 134, BUTTON, "active tab beside the compact history buttons")
        app.move(82, 128)
        xdotool("click", "--repeat", "8", "5")
        app.click(159, 195)
        wait_for(lambda: xdotool("getwindowname", app.window).startswith("Ranger.png"),
                 "scroll past the explorer header at minimum window size")


def verify_brush(binary):
    with editor(binary) as app:
        app.expect(314, 155, SKY, "viewport")
        app.move(117, 260)
        xdotool("key", "p")
        time.sleep(0.25)

        def stepper():
            return app.image(517, 121, 86, 19).tobytes()

        pixel = stepper()
        xdotool("key", "bracketright", "bracketright")
        wait_for(lambda: stepper() != pixel, "keyboard brush size")
        app.move(560, 131)
        xdotool("click", "--repeat", "2", "--delay", "140", "1")
        app.move(117, 260)
        wait_for(lambda: stepper() == pixel, "double-click resets to Pixel")
        app.expect(588, 163, SKY, "presets closed after reset")


def verify_scene_launch(binary):
    scene = ROOT / "tests/fixtures/scene-details.litematic"
    with editor(binary, launch_files=[scene]) as app:
        app.expect(300, 200, (153, 189, 255), "sky at the automatic spawn")
        app.expect(557, 650, (83, 67, 43), "wooden post in the imported scene")
        app.expect(141, 223, (255, 255, 255), "editor beside the scene")


def verify_placement(binary):
    scene = ROOT / "tests/fixtures/scene-details.litematic"
    with editor(binary, scene="litematica", litematic_path=str(scene),
                scene_position=[0, 0, 0], scene_position_set=True) as app:
        app.expect(300, 200, (179, 207, 255), "custom scene")
        app.scenes()
        app.click(1099, 120)
        app.expect(810, 698, (178, 98, 71), "unobstructed placement camera above the platform")
        assert app.color(125, 77, (255, 255, 255))
        app.click(534, 52)
        app.expect(141, 223, (255, 255, 255), "editor after placement")


def verify_walkthrough(binary):
    scene = ROOT / "tests/fixtures/scene-details.litematic"

    def add_boots(folder):
        # A bare outer layer hides a legwear/arm joint mix-up. Put bright
        # pixels only on the two cuffs so we can locate them in both views.
        path = folder / "Hero.png"
        with Image.open(path) as skin:
            tags = PngImagePlugin.PngInfo()
            tags.add_text("Model", skin.info["Model"])
            tags.add_text("ModelChecked", "1")
            dressed = skin.convert("RGBA")
        for y in (44, 60):
            dressed.paste((255, 0, 255, 255), (0, y, 16, y + 4))
        dressed.save(path, pnginfo=tags)
        return path.name

    with editor(binary, prepare=add_boots, scene="litematica", litematic_path=str(scene),
                scene_position=[0, 0, 0], scene_position_set=True, infinite_mouse=False) as app:
        app.expect(300, 200, (179, 207, 255), "custom scene")

        def terrain():
            return app.image(813, 461, 224, 213).tobytes()

        spawn = terrain()
        app.click(869, 90)
        inverted_sky = (76, 48, 0)
        app.expect(715, 450, inverted_sky, "first-person HUD")
        app.click(1078, 719)
        app.expect(715, 173, (255, 255, 255), "walkthrough hint")
        # Walking captures input while preserving both bars and the sidebar.
        assert app.color(141, 223, (255, 255, 255))
        assert app.color(715, 450, inverted_sky)
        xdotool("key", "F5")
        # Sample a patch of the blue-green shirt. The idle pose moves slightly.
        def rear_view():
            shirt = app.image(704, 500, 20, 20)
            return all(r < 10 and 90 < g < 158 and abs(g - b) < 8
                       for (r, g, b) in (shirt.getpixel(point) for point in [(0, 0), (9, 8), (19, 19)]))

        wait_for(rear_view, "rear third-person camera")
        # The lime glyphs exercise lightmap entry 255, the last in the table.
        def lit_sign():
            area = app.image(386, 482, 74, 29)
            return any(g > 215 and b < 24 and r > 140 for _, (r, g, b) in area.getcolors(74 * 29))

        wait_for(lit_sign, "glowing sign on the platform")

        def boots_on_feet():
            body = app.image(664, 530, 100, 100)

            def boot(x, y):
                r, g, b = body.getpixel((x - 664, y - 530))
                return r > 90 and g < 5 and b > 90

            return boot(702, 617) and boot(727, 617) and not boot(679, 545) and not boot(750, 545)

        wait_for(boots_on_feet, "legwear on the feet in rear view")
        # Xvfb has no Alt-Tab switcher. Move keyboard focus to the desktop,
        # then back to the editor, just as a window manager would.
        info = subprocess.check_output(["xwininfo", "-root", "-int"], text=True)
        root = info.split("Window id: ")[1].split()[0]
        xdotool("windowfocus", "--sync", root)
        time.sleep(0.25)
        assert rear_view(), "focus loss left walk mode"
        xdotool("windowfocus", "--sync", app.window)
        xdotool("key", "F5")
        wait_for(lambda: app.color(715, 450, (127, 84, 64), 32), "front camera after focus returns")
        wait_for(boots_on_feet, "legwear on the feet in front view")
        xdotool("key", "F5")
        app.expect(715, 450, inverted_sky, "first person after cycling the walk camera")
        xdotool("key", "F5")
        wait_for(rear_view, "rear camera before moving")

        def platform():
            return app.image(290, 460, 320, 220).tobytes()

        # Noclip removes ground collision as a possible reason for stopping.
        # Let the flight FOV settle before comparing the wooden platform.
        xdotool("key", "n")
        time.sleep(1.25)
        initial = platform()
        xdotool("keydown", "w")
        try:
            time.sleep(0.25)
            xdotool("windowfocus", "--sync", root)
        finally:
            xdotool("keyup", "w")
        # The editor never receives the physical W release.
        time.sleep(0.2)
        still = platform()
        assert still != initial, "W did not move the player"
        time.sleep(0.25)
        assert platform() == still, "walk advanced while unfocused"
        xdotool("windowfocus", "--sync", app.window)
        time.sleep(0.35)
        assert platform() == still, "stuck movement or a camera jump after regaining focus"
        xdotool("key", "Escape")
        app.expect(715, 450, inverted_sky, "pause and release mouse")
        # The player remains where they stopped even if a skin tab is replaced.
        sky = app.image(275, 203, 455, 190).tobytes()
        xdotool("key", "alt+1")
        app.expect(710, 450, (0, 113, 113), "3D after leaving first person")
        stopped = terrain()
        assert stopped != spawn, "returning to 3D teleported the player to spawn"
        xdotool("key", "ctrl+h")
        app.expect(330, 450, (229, 229, 229), "Hybrid after walking")
        xdotool("key", "alt+1")
        wait_for(lambda: terrain() == stopped, "same position after Hybrid")
        app.click(869, 90)
        app.expect(715, 450, inverted_sky, "resume editing at eye level")
        assert app.image(275, 203, 455, 190).tobytes() == sky
        app.click(87, 198)
        wait_for(lambda: xdotool("getwindowname", app.window).startswith("Knight.png"),
                 "another skin in the same world")
        assert app.image(275, 203, 455, 190).tobytes() == sky


def verify_library(binary):
    with editor(binary) as app:
        app.expect(314, 155, SKY, "editor")
        app.click(66, 173)
        xdotool("key", "ctrl+r")
        app.expect(388, 354, (255, 255, 255), "rename modal")
        # The field contains just the stem with its caret after the last letter.
        xdotool("type", "ine")
        xdotool("key", "Return")
        path = app.folder / "Heroine.png"
        wait_for(path.is_file, "extension-preserving rename")
        assert not (app.folder / "Hero.png").exists()
        app.expect(314, 155, SKY, "return after rename")
        app.click(66, 173)
        xdotool("key", "Delete")
        wait_for(lambda: app.image(765, 429).getpixel((0, 0))[1] < 100, "delete warning")
        xdotool("key", "Escape")
        app.expect(314, 155, SKY, "cancel deletion")
        assert path.is_file()
        xdotool("key", "ctrl+shift+n")
        app.expect(388, 354, (255, 255, 255), "new folder modal")
        xdotool("type", "Samples")
        xdotool("key", "Return")
        wait_for((app.folder / "Samples").is_dir, "folder with the typed name")


def verify_project(binary):
    with editor(binary) as app:
        app.expect(314, 155, SKY, "editor")
        app.click(68, 172, button=3)
        app.click(152, 186)
        folder = app.folder / "Hero Project"
        manifest = folder / "skin-project.json"
        wait_for(manifest.is_file, "project created beside the original")
        app.expect(210, 120, (224, 224, 224), "selected base layer")
        # Open the gallery directly from Layers, then from Skin explorer.
        for explore in (False, True):
            if explore:
                app.click(19, 51)
                app.expect(24, 210, (224, 224, 224), "project selected in the explorer")
            app.click(51, 51)
            app.expect(300, 200, (246, 246, 246), "gallery from the project header")
            xdotool("key", "Escape")
            app.expect(314, 155, SKY, "return to project")
        app.click(92, 51)
        app.expect(210, 120, (224, 224, 224), "Layers after the Gallery button")
        app.click(15, 89)  # add a blank layer
        app.click(68, 90)  # duplicate
        app.expect(36, 116, (125, 130, 133), "transparent layer checkerboard")
        app.move(105, 193)
        xdotool("mousedown", "1")
        try:
            app.move(370, 230)
            app.expect(391, 251, (125, 130, 133), "layer preview above the canvas")
            app.move(107, 124)
            app.expect(391, 251, SKY, "preview follows the pointer")
            app.expect(80, 108, BUTTON, "insertion line above the top layer")
            xdotool("key", "Escape")
            wait_for(lambda: not app.color(80, 108, BUTTON), "cancelled insertion")
        finally:
            xdotool("mouseup", "1")
        app.expect(186, 193, (224, 224, 224), "cancel keeps the original layer order")
        # Press the same spot again. The cancelled drag must not count as
        # the first click of a double-click and open the rename dialog.
        app.drag((105, 193), (105, 124))
        app.expect(186, 124, (224, 224, 224), "drop moves the layer to the top")
        app.drag((105, 124), (105, 193))
        app.expect(186, 193, (224, 224, 224), "drop moves the layer back to the bottom")
        app.click(135, 122)
        xdotool("keydown", "Control_L")
        try:
            app.click(135, 158)
        finally:
            xdotool("keyup", "Control_L")
        app.expect(186, 160, (224, 224, 224), "multi-layer selection")
        app.click(193, 90)
        app.expect(396, 346, (255, 255, 255), "merge confirmation")
        xdotool("key", "Escape")
        app.expect(314, 155, SKY, "cancel merge")
        app.click(147, 51)
        app.click(85, 90)
        app.expect(388, 354, (255, 255, 255), "preset name")
        xdotool("type", "Layers")
        xdotool("key", "Return")
        app.expect(314, 155, SKY, "preset saved")
        xdotool("key", "ctrl+h")
        app.expect(330, 450, (229, 229, 229), "Hybrid project before opening Notes")
        app.click(202, 51)
        app.click(239, 128)
        app.drag((683, 311), (747, 372))
        xdotool("key", "ctrl+s")
        wait_for(lambda: bool(json.loads(manifest.read_text())["overlays"]), "saved drawing")
        project = json.loads(manifest.read_text())
        assert project["model"] == "Players/Steve"
        assert [entry["name"] for entry in project["layers"]] == [
            "Hero", "Layer 2", "Layer 2 (Copy)",
        ]
        assert project["presets"] == [{"name": "Layers", "visible": [1, 2, 3], "order": [1, 2, 3]}]
        assert all((folder / name).is_file() for name in project["files"].values())
        assert (app.folder / "Hero.png").is_file()
        drawing = project["overlays"][0]
        assert all(abs(v - target) < 0.005 for v, target in zip(drawing["position"], [0.41, 0.103]))
        stroke = drawing["content"]["drawing"]["strokes"][0]
        assert stroke["color"] == [255, 255, 255, 255] and stroke["width"] == 1.0
        assert stroke["points"][0] == [0.0, 0.0]
        assert all(abs(v - target) < 0.005 for v, target in zip(stroke["points"][-1], [0.182, 0.174]))


if __name__ == "__main__":
    executable = Path(sys.argv[1]).resolve()
    for verify in (verify_viewport, verify_camera, verify_split, verify_fractional_split, verify_detached, verify_resize,
                   verify_gallery, verify_folders, verify_zoomed_sidebar, verify_responsive, verify_floating,
                   verify_brush, verify_scene_launch, verify_placement, verify_walkthrough, verify_library,
                   verify_project):
        verify(executable)
        print(f"{verify.__name__} passed", flush=True)
