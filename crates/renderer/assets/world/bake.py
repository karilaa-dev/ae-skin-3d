"""Bake static block geometry, first-frame textures and state rules from a vanilla client jar.

Usage: python bake.py path/to/26.4-client.jar (requires Pillow).
Source: https://piston-data.mojang.com/v1/objects/4c2bf9e253762186ec9d85a4583ace96caa2a82e/client.jar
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

import block_attachments
import special_blocks
import special_static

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


def first_frame(path):
    im = Image.open(io.BytesIO(jar.read(path))).convert("RGBA")
    # An unanimated rectangular entity skin uses the entire sheet.
    if path + ".mcmeta" not in jar.NameToInfo:
        return im
    animation = json.loads(jar.read(path + ".mcmeta")).get("animation")
    if animation is None:
        return im
    size = min(im.size)
    width = animation.get("width", im.width if "height" in animation else size)
    height = animation.get("height", im.height if "width" in animation else size)
    frame = (animation.get("frames") or [0])[0]
    index = frame["index"] if isinstance(frame, dict) else frame
    row, col = divmod(index, im.width // width)
    return im.crop((col * width, row * height, (col + 1) * width, (row + 1) * height))


def tile(name):
    name = clean(name)
    if name not in tiles_by_name:
        im = special_blocks.special_image(name, jar) or special_static.special_texture(name, jar)
        if im is None:
            path = ROOT + "textures/" + name + ".png"
            if path not in jar.NameToInfo:
                return 0
            im = first_frame(path)
        tiles_by_name[name] = len(tiles)
        tiles.append(im)
    return tiles_by_name[name]


@cache
def model(name):
    special = (
        special_blocks.special_model(name)
        or special_static.special_model(name)
        or block_attachments.model(name)
    )
    if special is not None:
        return special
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
    # Face textures name slots, with an optional '#' prefix in vanilla JSON.
    if not key.startswith("#") and key in textures:
        key = "#" + key
    visited = set()
    while isinstance(key, str) and key.startswith("#") and key not in visited:
        visited.add(key)
        key = textures.get(key[1:], "")
    if isinstance(key, dict):
        return tile(key["sprite"]), key.get("force_translucent", False)
    return tile(key), False


@cache
def alpha_range(tile_id, rect):
    # The Java renderer assigns a render pass per face's UV rectangle.
    im = tiles[tile_id]
    u0, v0, u1, v1 = rect
    x = min(im.width - 1, max(0, math.floor(u0 * im.width / 16)))
    y = min(im.height - 1, max(0, math.floor(v0 * im.height / 16)))
    right = max(x + 1, min(im.width, math.ceil(u1 * im.width / 16)))
    bottom = max(y + 1, min(im.height, math.ceil(v1 * im.height / 16)))
    alpha = im.crop((x, y, right, bottom)).getchannel("A").histogram()
    return not any(alpha[:255]), any(alpha[1:255])


def rotate(p, axis, degrees, origin=(0, 0, 0), rescale=False):
    if degrees == 0:
        return p
    i, j = {"x": (1, 2), "y": (2, 0), "z": (0, 1)}[axis]
    p = [a - b for a, b in zip(p, origin)]
    a, b = p[i], p[j]
    c, s = math.cos(math.radians(degrees)), math.sin(math.radians(degrees))
    k = 1 / max(abs(c), abs(s)) if rescale else 1
    p[i], p[j] = k * (a * c - b * s), k * (a * s + b * c)
    return [a + b for a, b in zip(p, origin)]


def turn(p, x, y, origin, z=0):
    # Variant rotations compose as Z * Y * X, so the z quadrant applies last.
    return rotate(rotate(rotate(p, "x", -x, origin), "y", -y, origin), "z", -z, origin)


def direction(d, x, y, z=0):
    v = turn(normals[d], x, y, (0, 0, 0), z)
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


@cache
def locked_uv_axes(face, x, y, z):
    dest = direction(face, x, y, z)
    unit = list(itertools.product((0, 16), repeat=3))
    projected = [auto_uv(dest, turn(unit[k], x, y, (8, 8, 8), z)) for k in corners[face]]
    # The transformed unit face maps each source U/V axis to a signed cardinal axis.
    origin = tuple(round(coord) for coord in projected[0])
    u_axis = tuple(round((a - b) / 16) for a, b in zip(projected[3], origin))
    v_axis = tuple(round((a - b) / 16) for a, b in zip(projected[1], origin))
    return origin, u_axis, v_axis


def cube(texture):
    return {
        "from": [0, 0, 0],
        "to": [16, 16, 16],
        "faces": {n: {"texture": texture, "cullface": n} for n in faces},
    }


models, model_ids = [], {}


@cache
def bake(name, x=0, y=0, uvlock=False, z=0):
    textures, elements, ambient = model(name)
    # Fluids are meshed against their neighbors at runtime. Invisible vanilla
    # models (light, moving piston, early upper crops) have no scene faces.
    if name == "block/__missing":
        elements = [cube("#particle")]
    if not elements:
        ambient = False
    baked = bytearray()
    solid = False
    cube_shape = False
    for e in elements:
        a, b = e["from"], e["to"]
        vertices = e.get("vertices") or list(itertools.product(*zip(a, b)))
        rot = e.get("rotation", {})
        full = (
            a == [0, 0, 0] and b == [16, 16, 16] and len(e["faces"]) == 6
            and not rot and "vertices" not in e
        )
        cube_shape |= full
        override = e.get("shade_direction_override")
        shade = 1 + direction(faces.index(override), x, y, z) if override else 0
        for dir_name, face in e["faces"].items():
            d = faces.index(dir_name)
            p = [vertices[i] for i in corners[d]]
            if "uv" in face:
                u, v, s, t = face["uv"]
                uv = [(u, v), (u, t), (s, t), (s, v)]
            else:
                uv = [auto_uv(d, v) for v in p]
            rotation = face.get("rotation", 0) // 90
            uv = [uv[(i + rotation) % 4] for i in range(4)]
            if uvlock and (x or y or z):
                # FaceBakery transforms each UV around the sprite center. Rotating
                # just the corner indices samples the wrong part of a partial face.
                origin, u_axis, v_axis = locked_uv_axes(d, x, y, z)
                uv = [
                    tuple(origin[k] + u * u_axis[k] + v * v_axis[k] for k in range(2))
                    for u, v in uv
                ]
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
            p = [turn(v, x, y, (8, 8, 8), z) for v in p]
            tile_id, forced = tex(textures, face["texture"])
            if tile_id == 0 and name != "block/__missing":
                raise ValueError(f"Unresolved texture {face['texture']} in {name}")
            us, vs = zip(*uv)
            opaque, translucent = alpha_range(tile_id, (min(us), min(vs), max(us), max(vs)))
            full &= opaque and not forced
            cull = (
                direction(faces.index(face["cullface"]), x, y, z)
                if "cullface" in face
                else 7
            )
            vals = [round(c * 256) for v in p + uv for c in v]
            baked += struct.pack(
                "<20hHbB",
                *vals,
                tile_id,
                cull | (int(forced or translucent) << 3),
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
                clean(m["model"]),
                m.get("x", 0),
                m.get("y", 0),
                m.get("uvlock", False),
                m.get("z", 0),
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
    special = special_blocks.special_variants(block_name, state) or special_static.special_variants(
        block_name, state, jar
    )
    if special is not None:
        rows = [
            [predicate, [[bake(model_name, 0, degrees), 1]]]
            for predicate, model_name, degrees in special
        ]
    elif "variants" in state:
        rows = [
            [dict(p.split("=", 1) for p in key.split(",") if p), choices(v)]
            for key, v in state["variants"].items()
        ]
    else:
        rows = [[r.get("when", {}), choices(r["apply"])] for r in state["multipart"]]
    rows.extend(
        [predicate, [[bake(model_name, 0, y), 1]]]
        for predicate, model_name, y in block_attachments.rules(block_name)
    )
    rules[block_name] = rows


def write_gz(name, data):
    (OUT / name).write_bytes(gzip.compress(data, mtime=0))


write_gz("states.json.gz", json.dumps(rules, separators=(",", ":")).encode())
# Pack native-resolution sprites in rows. Sorting by height keeps rows dense
# and the fixed width leaves room for the adjacent entity and sign sheets.
fluid_sprites = [tile("block/" + name) for name in (
    "water_still", "water_flow", "water_overlay", "lava_still", "lava_flow"
)]
banner_sprites = special_blocks.banner_sprites(jar, tile)
width = 640
x, y, row_height = 0, 0, 0
rects = [None] * len(tiles)
for i in sorted(range(len(tiles)), key=lambda i: tiles[i].height, reverse=True):
    w, h = tiles[i].size
    if x + w > width:
        x, y, row_height = 0, y + row_height, 0
    rects[i] = x, y, w, h
    x += w
    row_height = max(row_height, h)
(OUT / "banner-patterns.json").write_text(json.dumps(
    {k: rects[v] for k, v in banner_sprites.items()}, separators=(",", ":")
))
if y + row_height > 2048:
    raise ValueError("Packed world sprites exceed the WebGL2 texture limit")
atlas = Image.new("RGBA", (width, y + row_height))
for im, (x, y, _, _) in zip(tiles, rects):
    atlas.paste(im, (x, y))
sprites = struct.pack("<H", len(rects)) + b"".join(struct.pack("<4H", *r) for r in rects)
write_gz("models.bin.gz", sprites + struct.pack("<5H", *fluid_sprites) + b"".join(models))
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
    f"{len(rules)} blocks, {len(models)} distinct models, {len(tiles)} sprites in {atlas.size}"
)
