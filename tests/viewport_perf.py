"""Measure camera motion and brush input using X11 presentation events.

Run in an isolated 1170 × 775 or larger X11 display, with python-xlib, xdotool
and Pillow installed. Use the same display and driver settings across binaries.
Example usage

    python tests/viewport_perf.py path/to/editor --rounds 3
    python tests/viewport_perf.py path/to/editor --scene plains meadow192 meadow320 --scenario orbit paint
    python tests/viewport_perf.py old new --scene studio --scenario hover paint sheet-paint --size 1024 --layers 4

The output is JSON Lines. Intervals are in milliseconds, based on XDamage
server timestamps. They measure window updates, independent of the toolkit.
"""

import argparse
import json
from pathlib import Path
import statistics
import tempfile
import time

from Xlib import X, display
from Xlib.ext import damage, xtest
from PIL import Image, PngImagePlugin

from editor_parity import editor, xdotool
from linux_desktop import wait_for
from meadow import meadow


def prepare_skin(folder, size, layers):
    """Build fixtures before launch so resizing and encoding aren't timed."""
    hero = folder / "Hero.png"
    if size == 64 and layers == 1:
        return hero.name
    with Image.open(hero) as source:
        image = source.convert("RGBA").resize((size, size), Image.Resampling.NEAREST)
    if layers == 1:
        tags = PngImagePlugin.PngInfo()
        tags.add_text("Model", "Players/Steve")
        tags.add_text("ModelChecked", "1")
        image.save(hero, pnginfo=tags)
        return hero.name
    project = folder / "Costumes"
    project.mkdir()
    manifest = dict(version=3, model="Players/Steve", active=layers - 1, files={},
                    layers=[], presets=[], show_overlays=True)
    blank = Image.new("RGBA", image.size)
    for i in range(1, layers + 1):
        name = f"layer-{i:03d}-{i:016x}.png"
        (image if i == 1 else blank).save(project / name)
        manifest["files"][str(i)] = name
        manifest["layers"].append(dict(id=i, name=f"Layer {i}", visible=True))
    (project / "skin-project.json").write_text(json.dumps(manifest))
    return project.name


def measure(app, duration, scenario):
    orbit = scenario == "orbit"
    held = orbit or scenario.endswith("paint")
    x, y = (707, 425) if orbit else (717, 443)
    span = 120 if orbit else (173 if scenario.startswith("sheet") else 34)
    sample = (x - span - 12, y - 104, span * 2 + 24, 208)
    app.move(60, 48)
    xdotool("key", "c" if orbit else "p")
    time.sleep(0.15)
    initial = app.image(*sample).tobytes()
    connection = display.Display()
    connection.damage_query_version()
    window = connection.create_resource_object("window", int(app.window))
    identifier = window.damage_create(damage.DamageReportRawRectangles)
    stamps = []
    app.move(x, y)
    if held:
        xdotool("mousedown", "1")
    try:
        time.sleep(0.18)
        started = time.perf_counter()
        while (age := time.perf_counter() - started) < duration:
            # Keep the brush on the model and give every build the same path.
            phase = int(age * (360 if orbit else 500))
            dx = abs(phase % (4 * span) - 2 * span) - span
            dy = abs(phase % 136 - 68) - 34
            xtest.fake_input(connection, X.MotionNotify, x=app.origin[0] + x + dx,
                             y=app.origin[1] + y + dy)
            connection.flush()
            while connection.pending_events():
                event = connection.next_event()
                if (getattr(event, "damage", None) == identifier and 0.4 < age < duration - 0.05
                        and event.area.width >= 585):
                    stamps.append(event.timestamp)
            time.sleep(0.0025)
        if not held:
            # The path can end just off the avatar. Verify a known brush hit.
            app.move(x, y)
            time.sleep(0.1)
        changed = app.image(*sample).tobytes() != initial
    finally:
        if held:
            xdotool("mouseup", "1")
        connection.damage_destroy(identifier)
        connection.close()
        if scenario.endswith("paint"):
            # Restore the scratch document outside the measured interval.
            xdotool("key", "ctrl+z")
            time.sleep(0.25)

    # A single presentation can damage multiple rectangles within the same tick.
    intervals = [(b - a) % (1 << 32) for a, b in zip(stamps, stamps[1:]) if a != b]
    if not changed or len(intervals) < 10:
        raise RuntimeError(f"Could not observe {scenario} and repeated window updates")
    return dict(samples=len(intervals), median_ms=statistics.median(intervals),
                p90_ms=round(statistics.quantiles(intervals, n=10)[8], 2),
                mean_ms=round(statistics.mean(intervals), 2))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", nargs="+", type=Path)
    parser.add_argument("--rounds", type=int, default=1)
    parser.add_argument("--seconds", type=float, default=4.1)
    parser.add_argument("--scene", nargs="+", choices=("studio", "superflat", "plains", "meadow64", "meadow192", "meadow320"),
                        default=("studio", "superflat", "plains"))
    parser.add_argument("--scenario", nargs="+", default=("orbit",),
                        choices=("orbit", "hover", "paint", "sheet-hover", "sheet-paint"))
    parser.add_argument("--size", type=int, default=64, choices=(64, 128, 256, 512, 1024, 2048))
    parser.add_argument("--layers", type=int, default=1, choices=range(1, 17))
    parser.add_argument("--raised", action="store_true")
    args = parser.parse_args()

    with tempfile.TemporaryDirectory() as scratch:
        run(args, Path(scratch))


def run(args, scratch):
    def prepare(folder):
        return prepare_skin(folder, args.size, args.layers)

    fixtures = {}
    for scene in args.scene:
        if scene.startswith("meadow"):
            path = scratch / f"{scene}.litematic"
            count = meadow(path, int(scene.removeprefix("meadow")))
            fixtures[scene] = (str(path), count)

    for n in range(args.rounds):
        for scene in args.scene:
            prefs = dict(scene=scene)
            blocks = None
            if scene in fixtures:
                filename, blocks = fixtures[scene]
                prefs.update(scene="litematica", litematic_path=filename, scene_position_set=True,
                             scene_position=[0.5, 0, 0.5])
            # Rotate the starting build in each round to reduce order effects.
            offset = n % len(args.binary)
            for scenario in args.scenario:
                mode = "texture" if scenario.startswith("sheet") else "perspective"
                for path in args.binary[offset:] + args.binary[:offset]:
                    with editor(path.resolve(), prepare=prepare, **prefs, infinite_mouse=False,
                                view_mode=mode, brush_size=8, texture_overlay=False,
                                skin_layers_3d=args.raised) as app:
                        if mode == "perspective" and (blocks or scene == "plains"):
                            wait_for(lambda: app.color(275, 648, (90, 118, 55)) and
                                     len(app.image(272, 635, 176, 88).getcolors(16384)) >= 25,
                                     "visible, textured terrain")
                            time.sleep(0.4)
                        else:
                            time.sleep(0.9 if scene == "studio" else 2.3)
                        result = measure(app, args.seconds, scenario)
                    print(json.dumps(dict(binary=path.name, scene=scene, run=n + 1,
                                          scenario=scenario, size=args.size, layers=args.layers,
                                          raised=args.raised, blocks=blocks, **result)), flush=True)


if __name__ == "__main__":
    main()
