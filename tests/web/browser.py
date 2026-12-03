"""Exercise the GPUI site in headless Chromium (requires Playwright and Pillow)."""

import argparse
import base64
import io
import json
from contextlib import contextmanager
from functools import partial
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
import shutil
import tempfile
import threading
import time

from PIL import Image
from playwright.sync_api import expect, sync_playwright


@contextmanager
def serve_site(site, root):
    # Host under a prefix, like a project website on a static hosting service.
    (root / "skin-editor").symlink_to(site, target_is_directory=True)
    handler = partial(SimpleHTTPRequestHandler, directory=root)
    with ThreadingHTTPServer(("127.0.0.1", 0), handler) as server:
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            yield f"http://127.0.0.1:{server.server_port}/skin-editor/"
        finally:
            server.shutdown()
            thread.join()


def download_pixels(page, name):
    # In the default Toolbars layout, Download skin follows the two Save buttons.
    with page.expect_download() as pending:
        page.mouse.click(290, 89)
    download = pending.value
    assert download.suggested_filename == name, download.suggested_filename
    with Image.open(download.path()) as png:
        assert png.format == "PNG"
        return png.convert("RGBA")


def blue_model_texel(page):
    deadline = time.monotonic() + 10
    while time.monotonic() < deadline:
        screen = Image.open(io.BytesIO(page.screenshot())).convert("RGB")
        for y in range(365, 620, 4):
            for x in range(700, 870, 4):
                red, green, blue = screen.getpixel((x, y))
                if blue > 2 * green and green > 2 * red:
                    return (x, y)
    raise AssertionError("The imported blue model did not render")


def import_player(page, source):
    player = "SampleAlex"
    texture = "textures.minecraft.net/texture/" + "a" * 64
    textures = {"textures": {"SKIN": {"url": "http://" + texture, "metadata": {"model": "slim"}}}}
    value = base64.b64encode(json.dumps(textures).encode()).decode()
    profile = {"username": player, "properties": [{"name": "textures", "value": value}]}
    cors = {"Access-Control-Allow-Origin": "*"}
    page.route(f"https://playerdb.co/api/player/minecraft/{player}",
               lambda route: route.fulfill(json={"success": True, "data": {"player": profile}}, headers=cors))
    page.route("https://" + texture, lambda route: route.fulfill(path=source, headers=cors))

    # Use File → Import Minecraft player… and submit its focused username field.
    page.mouse.click(23, 16)
    page.mouse.click(106, 141)
    page.keyboard.type(player)
    page.keyboard.press("Enter")
    expect(page).to_have_title(f"{player}.png — AE Skin 3D")
    with Image.open(source) as skin:
        assert download_pixels(page, f"{player}.png").tobytes() == skin.convert("RGBA").tobytes()
    model = page.evaluate("""name => JSON.parse(localStorage.getItem('ae-skin-3d.library.v2'))
        .files['Skins/' + name + '.png'].model""", player)
    assert model == "Players/Alex"


def verify(page, url, scratch):
    errors = []
    page.on("pageerror", lambda error: errors.append(str(error)))
    page.goto(url)
    expect(page).to_have_title("Steve.png — AE Skin 3D", timeout=60000)
    expect(page.locator("canvas")).to_have_count(1)
    expect(page.locator("input[webkitdirectory]")).to_have_count(0)
    assert download_pixels(page, "Steve.png").size == (64, 64)

    # A solid color makes a single pencil mark visible and easy to compare.
    name = "BrowserTest.png"
    source = scratch / name
    original = Image.new("RGBA", (64, 64), (17, 70, 210, 255))
    original.save(source)
    with page.expect_file_chooser() as chooser:
        page.keyboard.press("Control+i")
    chooser.value.set_files(source)
    expect(page).to_have_title(f"{name} — AE Skin 3D")
    assert download_pixels(page, name).tobytes() == original.tobytes()

    # Pick a rendered blue texel near the center of the 3D viewport. Lighting
    # changes its brightness on each face, but blue stays the dominant channel.
    page.keyboard.press("p")
    page.mouse.click(*blue_model_texel(page))
    assert download_pixels(page, name).tobytes() != original.tobytes()
    page.keyboard.press("Control+z")
    assert download_pixels(page, name).tobytes() == original.tobytes()

    # Desktop shortcuts select the 2D sheet and pencil tool. Click a texel near
    # the center of the sheet in this fixed 1280 × 900 viewport.
    page.keyboard.press("Alt+2")
    page.keyboard.press("p")
    page.mouse.click(740, 450)
    edited = download_pixels(page, name)
    assert edited.size == original.size and edited.tobytes() != original.tobytes()
    page.keyboard.press("Control+z")
    assert download_pixels(page, name).tobytes() == original.tobytes()
    page.keyboard.press("Control+y")
    assert download_pixels(page, name).tobytes() == edited.tobytes()

    page.keyboard.press("Control+s")
    page.reload()
    expect(page).to_have_title(f"{name} — AE Skin 3D", timeout=60000)
    assert download_pixels(page, name).tobytes() == edited.tobytes()
    import_player(page, source)
    assert not errors, errors


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("site", type=Path, nargs="?", default=Path("target/web"))
    parser.add_argument("--chromium", default=shutil.which("chromium"),
                        help="Chromium executable (defaults to system or Playwright Chromium)")
    args = parser.parse_args()
    site = args.site.resolve()
    if not (site / "index.html").is_file():
        parser.error(f"Build the website before testing: {site}/index.html does not exist")
    with tempfile.TemporaryDirectory() as tmp, sync_playwright() as playwright:
        scratch = Path(tmp)
        with serve_site(site, scratch) as url:
            browser = playwright.chromium.launch(
                executable_path=args.chromium,
                args=["--enable-unsafe-swiftshader", "--use-angle=swiftshader"],
            )
            try:
                verify(browser.new_page(viewport={"width": 1280, "height": 900}), url, scratch)
            finally:
                browser.close()
    print("Browser skin workflow passed.")
