"""Static scene meshes for Java's conduit, decorated pot and End portal renderers."""

import io
import math
import re
from pathlib import PurePosixPath

from PIL import Image

from special_blocks import entity_box


POT_TEXTURES = "entity/decorated_pot/"
POT_SIDES = {"back": "north", "left": "west", "right": "east", "front": "south"}


def special_variants(block_name, state, jar):
    if block_name != "decorated_pot":
        return None
    prefix = "assets/minecraft/textures/" + POT_TEXTURES
    patterns = sorted(
        PurePosixPath(path).stem.removesuffix("_pottery_pattern")
        for path in jar.namelist()
        if path.startswith(prefix) and path.endswith("_pottery_pattern.png")
    )
    blank = "!" + "|".join(patterns)
    rows = [({}, "block/decorated_pot", 0)]
    for i, facing in enumerate(("north", "east", "south", "west")):
        for side in POT_SIDES:
            for pattern in ["brick", *patterns]:
                # Unknown decorations use the original blank terracotta side.
                value = blank if pattern == "brick" else pattern
                predicate = {"facing": facing, "pot_" + side: value}
                rows.append((predicate, f"pot/{side}/{pattern}", 90 * i))
    return rows


def special_model(name):
    if name.startswith("pot/"):
        _, side, pattern = name.split("/")
        sprite = "decorated_pot_side" if pattern == "brick" else pattern + "_pottery_pattern"
        face = {"texture": POT_TEXTURES + sprite, "uv": [1, 0, 15, 16]}
        wall = {"from": [1, 0, 1], "to": [15, 16, 15], "faces": {POT_SIDES[side]: face}}
        return {}, [wall], False
    if name == "block/decorated_pot":
        base = {
            "sheet": (32, 32),
            "texture": "#base",
            "origin": (0, 37, 16),
            "scale": (1, -1, -1),
        }
        neck = entity_box((4, 17, 4), (8, 3, 8), (0, 0), inflate=-0.1, **base)
        collar = entity_box((5, 20, 5), (6, 1, 6), (0, 5), inflate=0.2, **base)
        caps = {
            "from": [1, 0, 1], "to": [15, 16, 15],
            "faces": {
                "up": {"texture": "#base", "uv": [7, 13.5, 14, 6.5]},
                "down": {"texture": "#base", "uv": [0, 6.5, 7, 13.5]},
            },
        }
        return {"base": POT_TEXTURES + "decorated_pot_base"}, [neck, collar, caps], False
    if name == "block/conduit":
        shell = entity_box((-3, -3, -3), (6, 6, 6), (0, 0), sheet=(32, 16), origin=(8, 8, 8))
        return {"skin": "entity/conduit/base"}, [shell], False
    if name in ("block/end_portal", "block/end_gateway"):
        gateway = name.endswith("gateway")
        faces = ("down", "up", "north", "south", "west", "east") if gateway else ("down", "up")
        surface = {
            "from": [0, 0 if gateway else 6, 0], "to": [16, 16 if gateway else 12, 16],
            "light_emission": 15,
            "faces": {d: {"texture": "#surface", "uv": [0, 0, 16, 16]} for d in faces},
        }
        if gateway:
            for direction, face in surface["faces"].items():
                face["cullface"] = direction
        return {"surface": name.replace("block/", "generated/")}, [surface], False
    return None


def special_texture(name, jar):
    if name not in ("generated/end_portal", "generated/end_gateway"):
        return None
    # Sample the vanilla portal shader at game time zero for the static scene atlas.
    root = "assets/minecraft/"
    shader = jar.read(root + "shaders/core/rendertype_end_portal.fsh").decode()
    palette = shader.split("const vec3[] COLORS", 1)[1].split(");", 1)[0]
    colors = [tuple(map(float, rgb.split(","))) for rgb in re.findall(r"vec3\(([^)]+)\)", palette)]

    def texture(path):
        return Image.open(io.BytesIO(jar.read(root + "textures/" + path + ".png"))).convert("RGB")

    stars = texture("entity/end_portal/end_portal")
    sky = texture("environment/end_sky")
    layers = []
    num_layers = 16 if name.endswith("gateway") else 15
    for i, color in enumerate(colors[:num_layers], 1):
        angle = math.radians((i * i * 4321 + i * 9) * 2)
        scale = 4.5 - i / 4
        layers.append((scale * math.cos(angle), scale * math.sin(angle), 8.5 / i + 0.25, color))
    result = Image.new("RGBA", (128, 128))
    pixels = result.load()
    for y in range(result.height):
        for x in range(result.width):
            u, v = (x + 0.5) / result.width, (y + 0.5) / result.height
            background = sky.getpixel((int(u * sky.width), int(v * sky.height)))
            rgb = [weight * channel for weight, channel in zip(colors[0], background)]
            for co, si, offset, color in layers:
                tx = math.floor((co * u - si * v + offset) * stars.width) % stars.width
                ty = math.floor((si * u + co * v + 0.25) * stars.height) % stars.height
                for k, c in enumerate(stars.getpixel((tx, ty))):
                    rgb[k] += c * color[k]
            pixels[x, y] = (*[min(255, round(c)) for c in rgb], 255)
    return result
