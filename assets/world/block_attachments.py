"""The stationary book and bell parts submitted separately from their vanilla block models."""

import itertools
import math

from special_blocks import entity_box


def rules(block):
    if block == "bell":
        return [({}, "part/bell", 0)]
    if block == "enchanting_table":
        return [({}, "part/enchanting_book", 0)]
    if block == "lectern":
        return [({"facing": facing, "has_book": "true"}, "part/lectern_book", i * 90)
                for i, facing in enumerate(("north", "east", "south", "west"))]
    return []


def model(name):
    if name == "part/bell":
        skin = {"skin": "entity/bell/bell_body"}
        return skin, [entity_box((5, 6, 5), (6, 7, 6), (0, 0), sheet=(32, 32)),
                      entity_box((4, 4, 4), (8, 2, 8), (0, 13), sheet=(32, 32))], False
    if name not in ("part/enchanting_book", "part/lectern_book"):
        return None
    # BookModel at time zero. The lectern uses its fixed open pose, and the
    # enchanting table uses the resting (closed) pose of a newly loaded scene.
    lectern = name == "part/lectern_book"
    spread = 1.25 * 1.2 if lectern else 0
    slide = math.sin(spread)
    boxes = [
        ((-6, -5, -0.005), (6, 10, 0.005), (0, 0), math.pi + spread, 0, -1),
        ((0, -5, -0.005), (6, 10, 0.005), (16, 0), -spread, 0, 1),
        ((-1, -5, 0), (2, 10, 0.005), (12, 0), math.pi / 2, 0, 0),
        ((0, -4, -0.99), (5, 8, 1), (0, 10), spread, slide, 0),
        ((0, -4, -0.01), (5, 8, 1), (12, 10), -spread, slide, 0),
    ]
    if lectern:
        for page in (0.1, 0.9):
            boxes.append(((0, -4, 0), (5, 8, 0.005), (24, 10), spread * (1 - 2 * page), slide, 0))
    elements = []
    tilt = math.radians(67.5 if lectern else 80)
    for pos, dims, uv, yaw, shift_x, shift_z in boxes:
        box = entity_box(pos, dims, uv, sheet=(64, 32))
        vertices = []
        for x, y, z in itertools.product(*zip(box["from"], box["to"])):
            x, z = (x * math.cos(yaw) + z * math.sin(yaw) + shift_x,
                    z * math.cos(yaw) - x * math.sin(yaw) + shift_z)
            if lectern:
                y -= 2
            x, y = x * math.cos(tilt) - y * math.sin(tilt), x * math.sin(tilt) + y * math.cos(tilt)
            # A north-facing lectern applies -270 degrees around Y.
            if lectern:
                x, z = z, -x
            vertices.append([x + 8, y + (17 if lectern else 13.6), z + 8])
        box["vertices"] = vertices
        elements.append(box)
    return {"skin": "entity/enchantment/enchanting_table_book"}, elements, False
