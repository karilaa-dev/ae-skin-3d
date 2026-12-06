"""Bake static block geometry, first-frame textures and state rules from a vanilla client jar.

Usage: python bake.py path/to/26.3-client.jar (requires Pillow).
Source: https://piston-data.mojang.com/v1/objects/e877b6a07acd633fb3bb475002175cec036e7b87/client.jar
Minecraft block textures, sky artwork and models are copyright Mojang Studios / Microsoft.
"""

import gzip
import io
import itertools
import json
import math
import struct
import sys
from functools import cache
from pathlib import Path
from zipfile import ZipFile

from PIL import Image

OUT = Path(__file__).resolve().parent
jar = ZipFile(sys.argv[1])
ROOT = "assets/minecraft/"
faces = ["down", "up", "north", "south", "west", "east"]
corners = [
    [1, 0, 4, 5],
    [2, 3, 7, 6],
    [6, 4, 0, 2],
    [3, 1, 5, 7],
    [2, 0, 1, 3],
    [7, 5, 4, 6],
]
normals = [(0, -1, 0), (0, 1, 0), (0, 0, -1), (0, 0, 1), (-1, 0, 0), (1, 0, 0)]
tiles, tiles_by_name = [], {}
missing = Image.new("RGBA", (16, 16), "black")
missing.paste("#cc00cc", (0, 0, 8, 8))
missing.paste("#cc00cc", (8, 8, 16, 16))
tiles.append(missing)


def json_asset(path):
    return json.loads(jar.read(ROOT + path + ".json"))


def clean(name):
    return name.removeprefix("minecraft:")


def tile(name):
    name = clean(name)
    if name not in tiles_by_name:
        path = ROOT + "textures/" + name + ".png"
        if path not in jar.NameToInfo:
            return 0
        im = Image.open(io.BytesIO(jar.read(path))).convert("RGBA")
        im = im.crop((0, 0, im.width, min(im.height, im.width)))
        tiles_by_name[name] = len(tiles)
        tiles.append(im.resize((16, 16), Image.Resampling.NEAREST))
    return tiles_by_name[name]


@cache
def model(name):
    path = "models/" + name
    if ROOT + path + ".json" not in jar.NameToInfo:
        return {}, [], True
    data = json_asset(path)
    textures, elements, ambient = (
        model(clean(data["parent"])) if "parent" in data else ({}, [], True)
    )
    return (
        {**textures, **data.get("textures", {})},
        data.get("elements", elements),
        data.get("ambientocclusion", ambient),
    )


def tex(textures, key):
    visited = set()
    while isinstance(key, str) and key.startswith("#") and key not in visited:
        visited.add(key)
        key = textures.get(key[1:], "")
    return tile(key["sprite"] if isinstance(key, dict) else key)


def rotate(p, axis, degrees, origin=(0, 0, 0), rescale=False):
    if degrees == 0:
        return p
    i, j = {"x": (1, 2), "y": (2, 0), "z": (0, 1)}[axis]
    p = [a - b for a, b in zip(p, origin)]
    a, b = p[i], p[j]
    c, s = math.cos(math.radians(degrees)), math.sin(math.radians(degrees))
    k = 1 / c if rescale else 1
    p[i], p[j] = k * (a * c - b * s), k * (a * s + b * c)
    return [a + b for a, b in zip(p, origin)]


def turn(p, x, y, origin):
    return rotate(rotate(p, "x", -x, origin), "y", -y, origin)


def direction(d, x, y):
    v = turn(normals[d], x, y, (0, 0, 0))
    return normals.index(tuple(round(i) for i in v))


def auto_uv(d, p):
    x, y, z = p
    return [
        (x, 16 - z),
        (x, z),
        (16 - x, 16 - y),
        (x, 16 - y),
        (z, 16 - y),
        (16 - z, 16 - y),
    ][d]


def cube(texture):
    return {
        "from": [0, 0, 0],
        "to": [16, 16, 16],
        "faces": {n: {"texture": texture, "cullface": n} for n in faces},
    }


CHEST_SKINS = {
    "chest": "normal",
    "trapped_chest": "trapped",
    "ender_chest": "ender",
    "copper_chest": "copper",
    "exposed_copper_chest": "copper_exposed",
    "weathered_copper_chest": "copper_weathered",
    "oxidized_copper_chest": "copper_oxidized",
}


@cache
def chest(skin):
    # The chest renderer maps its base, lid and latch cuboids to a 64x64 entity sheet.
    image = Image.open(
        io.BytesIO(jar.read(ROOT + "textures/entity/chest/" + skin + ".png"))
    ).convert("RGBA")
    elements = []
    for part, low, high, v in [
        ("base", [1, 0, 1], [15, 10, 15], 19),
        ("lid", [1, 9, 1], [15, 14, 15], 0),
        ("latch", [7, 7, 0], [9, 11, 1], 0),
    ]:
        w, h, d = [b - a for a, b in zip(low, high)]
        rects = [
            (d + w, v, w, d),
            (d, v, w, d),
            (d, v + d, w, h),
            (2 * d + w, v + d, w, h),
            (0, v + d, d, h),
            (d + w, v + d, d, h),
        ]
        surfaces = {}
        for direction, (u, t, width, height) in zip(faces, rects):
            key = f"generated/{skin}_{part}_{direction}"
            crop = image.crop((u, t, u + width, t + height)).resize(
                (16, 16), Image.Resampling.NEAREST
            )
            tiles_by_name[key] = len(tiles)
            tiles.append(crop)
            surfaces[direction] = {"texture": key, "uv": [0, 0, 16, 16]}
        elements.append({"from": low, "to": high, "faces": surfaces})
    return elements


models, model_ids = [], {}


@cache
def bake(name, x=0, y=0, uvlock=False):
    textures, elements, ambient = model(name)
    if not elements:
        ambient = False
        # Fluids and block entities have no baked item/block faces in the vanilla model.
        # Preserve their occupied space with the particle material.
        if name.split("/")[-1] in CHEST_SKINS:
            elements = chest(CHEST_SKINS[name.split("/")[-1]])
        elif name in (
            "block/air",
            "block/light",
            "block/structure_void",
            "block/barrier",
        ):
            elements = []
        else:
            element = cube("#particle")
            if name in ("block/water", "block/lava"):
                element["to"][1] = 14
                if name == "block/water":
                    for face in element["faces"].values():
                        face["tintindex"] = 0
            elements = [element]
    baked = bytearray()
    solid = False
    cube_shape = False
    for e in elements:
        a, b = e["from"], e["to"]
        vertices = list(itertools.product(*zip(a, b)))
        rot = e.get("rotation", {})
        full = a == [0, 0, 0] and b == [16, 16, 16] and len(e["faces"]) == 6 and not rot
        cube_shape |= full
        override = e.get("shade_direction_override")
        shade = 1 + direction(faces.index(override), x, y) if override else 0
        for dir_name, face in e["faces"].items():
            d = faces.index(dir_name)
            p = [vertices[i] for i in corners[d]]
            if "uv" in face:
                u, v, s, t = face["uv"]
                uv = [(u, v), (u, t), (s, t), (s, v)]
            else:
                uv = [auto_uv(d, v) for v in p]
            rotation = face.get("rotation", 0) // 90
            if uvlock and (x or y):
                # Anchor face texture orientation in world space. Project the transformed
                # corners of a unit cube to find its new upper-left corner.
                dest = direction(d, x, y)
                unit = list(itertools.product((0, 16), repeat=3))
                orientation = [
                    auto_uv(dest, turn(unit[k], x, y, (8, 8, 8))) for k in corners[d]
                ]
                rotation -= min(
                    range(4), key=lambda i: sum(abs(c) for c in orientation[i])
                )
            uv = [uv[(i + rotation) % 4] for i in range(4)]
            if rot and "axis" in rot:
                p = [
                    rotate(
                        v,
                        rot["axis"],
                        rot["angle"],
                        rot.get("origin", (8, 8, 8)),
                        rot.get("rescale", False),
                    )
                    for v in p
                ]
            elif rot:
                for axis in ("x", "y", "z"):
                    p = [
                        rotate(v, axis, rot.get(axis, 0), rot.get("origin", (8, 8, 8)))
                        for v in p
                    ]
            p = [turn(v, x, y, (8, 8, 8)) for v in p]
            tile_id = tex(textures, face["texture"])
            full &= tiles[tile_id].getextrema()[3][0] == 255
            cull = (
                direction(faces.index(face["cullface"]), x, y)
                if "cullface" in face
                else -1
            )
            vals = [round(c * 256) for v in p + uv for c in v]
            baked += struct.pack(
                "<20hHbB",
                *vals,
                tile_id,
                cull,
                int(face.get("tintindex", -1) >= 0)
                | (shade << 1)
                | (e.get("light_emission", 0) << 4),
            )
        solid |= full
    record = (
        struct.pack(
            "<HB",
            len(baked) // 44,
            int(solid) | (int(ambient) << 1) | (int(cube_shape) << 2),
        )
        + baked
    )
    record = bytes(record)
    if record not in model_ids:
        model_ids[record] = len(models)
        models.append(record)
    return model_ids[record]


def choices(apply):
    return [
        [
            bake(
                clean(m["model"]), m.get("x", 0), m.get("y", 0), m.get("uvlock", False)
            ),
            m.get("weight", 1),
        ]
        for m in (apply if isinstance(apply, list) else [apply])
    ]


rules = {"_missing": [[{}, [[bake("block/__missing"), 1]]]]}
prefix = ROOT + "blockstates/"
for path in sorted(jar.namelist()):
    if not path.startswith(prefix) or not path.endswith(".json"):
        continue
    state = json.loads(jar.read(path))
    block_name = path[len(prefix) : -5]
    if block_name.removeprefix("waxed_") in CHEST_SKINS:
        model_name = clean(state["variants"][""]["model"])
        rows = [
            [{"facing": direction}, [[bake(model_name, 0, i * 90), 1]]]
            for i, direction in enumerate(("north", "east", "south", "west"))
        ]
    elif "variants" in state:
        rows = [
            [dict(p.split("=", 1) for p in key.split(",") if p), choices(v)]
            for key, v in state["variants"].items()
        ]
    else:
        rows = [[r.get("when", {}), choices(r["apply"])] for r in state["multipart"]]
    rules[path[len(prefix) : -5]] = rows


def write_gz(name, data):
    (OUT / name).write_bytes(gzip.compress(data, mtime=0))


write_gz("models.bin.gz", b"".join(models))
write_gz("states.json.gz", json.dumps(rules, separators=(",", ":")).encode())
side = math.ceil(math.sqrt(len(tiles)))
atlas = Image.new("RGBA", (side * 16, side * 16))
for i, im in enumerate(tiles):
    atlas.paste(im, ((i % side) * 16, (i // side) * 16))
atlas.save(OUT / "blocks.png", optimize=True)
sky = Image.new("RGBA", (256, 288))
for texture, position in [
    ("clouds", (0, 0)),
    ("celestial/sun", (0, 256)),
    ("celestial/moon/full_moon", (32, 256)),
]:
    path = ROOT + "textures/environment/" + texture + ".png"
    sky.paste(Image.open(io.BytesIO(jar.read(path))).convert("RGBA"), position)
sky.save(OUT.parent / "world-sky.png", optimize=True)
print(
    f"{len(rules)} blocks, {len(models)} distinct models, {len(tiles)} tiles in {side} columns"
)
