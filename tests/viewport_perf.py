"""Measure camera motion in a release build using X11 presentation events.

Run in an isolated 1170 × 775 or larger X11 display, with python-xlib, xdotool
and Pillow installed. Use the same display and driver settings across binaries.
Example usage

    python tests/viewport_perf.py path/to/editor --rounds 3

The output is JSON Lines. Intervals are in milliseconds, based on XDamage
server timestamps. They measure window updates, independent of the toolkit.
"""

import argparse
import json
from pathlib import Path
import statistics
import time

from Xlib import X, display
from Xlib.ext import damage, xtest

from editor_parity import editor, xdotool


def measure(app, duration):
    x, y = 707, 425
    # Earlier versions select a painting tool on launch. Use the camera in all builds.
    xdotool("key", "c")
    time.sleep(0.15)
    initial = app.image(x - 76, y - 104, 152, 208).tobytes()
    connection = display.Display()
    connection.damage_query_version()
    window = connection.create_resource_object("window", int(app.window))
    identifier = window.damage_create(damage.DamageReportRawRectangles)
    stamps = []
    app.move(x, y)
    xdotool("mousedown", "1")
    try:
        time.sleep(0.18)
        started = time.perf_counter()
        while (age := time.perf_counter() - started) < duration:
            # Use elapsed time so slower renderers get the same camera path.
            phase = int(age * 360)
            dx = abs((phase % 480) - 240) - 120
            dy = abs((phase % 136) - 68) - 34
            xtest.fake_input(connection, X.MotionNotify, x=app.origin[0] + x + dx,
                             y=app.origin[1] + y + dy)
            connection.flush()
            while connection.pending_events():
                event = connection.next_event()
                if (getattr(event, "damage", None) == identifier and 0.4 < age < duration - 0.05
                        and event.area.width >= 585):
                    stamps.append(event.timestamp)
            time.sleep(0.0025)
        changed = app.image(x - 76, y - 104, 152, 208).tobytes() != initial
    finally:
        xdotool("mouseup", "1")
        connection.damage_destroy(identifier)
        connection.close()

    # A single presentation can damage multiple rectangles within the same tick.
    intervals = [(b - a) % (1 << 32) for a, b in zip(stamps, stamps[1:]) if a != b]
    if not changed or len(intervals) < 10:
        raise RuntimeError("Could not observe camera motion and repeated window updates")
    return dict(samples=len(intervals), median_ms=statistics.median(intervals),
                p90_ms=round(statistics.quantiles(intervals, n=10)[8], 2),
                mean_ms=round(statistics.mean(intervals), 2))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", nargs="+", type=Path)
    parser.add_argument("--rounds", type=int, default=1)
    parser.add_argument("--seconds", type=float, default=4.1)
    parser.add_argument("--scene", nargs="+", choices=("studio", "superflat", "plains"),
                        default=("studio", "superflat", "plains"))
    args = parser.parse_args()
    for n in range(args.rounds):
        for scene in args.scene:
            # Rotate the starting build in each round to reduce order effects.
            offset = n % len(args.binary)
            for path in args.binary[offset:] + args.binary[:offset]:
                with editor(path.resolve(), scene=scene, infinite_mouse=False) as app:
                    time.sleep(0.9 if scene == "studio" else 2.3)
                    result = measure(app, args.seconds)
                print(json.dumps(dict(binary=path.name, scene=scene, run=n + 1, **result)),
                      flush=True)


if __name__ == "__main__":
    main()
