"""Static 26.3 block entity meshes using the vanilla ModelPart cuboid layout."""

import io
import json
import math
from functools import cache

from PIL import Image, ImageChops

# Vertex bits are x=4, y=2, z=1. ModelPart assigns its four UV corners in
# a different order to FaceBakery. Preserve the mapping when flipping axes.
MODEL_FACES = {
    "down": (5, 1, 0, 4), "up": (6, 2, 3, 7),
    "north": (4, 0, 2, 6), "south": (1, 5, 7, 3),
    "west": (0, 1, 3, 2), "east": (5, 4, 6, 7),
}
BLOCK_FACES = {
    "down": (1, 0, 4, 5), "up": (2, 3, 7, 6),
    "north": (6, 4, 0, 2), "south": (3, 1, 5, 7),
    "west": (2, 0, 1, 3), "east": (7, 5, 4, 6),
}
FACING_Y = {"north": 0, "east": 90, "south": 180, "west": 270}


def entity_box(position, size, uv, *, sheet=(64, 64), texture="#skin",
               origin=(0, 0, 0), scale=(1, 1, 1), inflate=0, mirror=False):
    """Map a ModelPart box to a block element, preserving native pixel UVs."""
    w, h, d = size
    u, v = uv
    a, b, c, e = u + d, u + d + w, u + 2*d + w, u + 2*(d+w)
    s, t = v + d, v + d + h
    rectangles = {
        "down": (a, v, b, s), "up": (b, s, b+w, v),
        "north": (a, s, b, t), "south": (c, s, e, t),
        "west": (u, s, a, t), "east": (b, s, c, t),
    }
    mask = sum(bit for bit, component in zip((4, 2, 1), scale) if component < 0)
    if mirror:
        mask ^= 4
    faces = {}
    for direction, model_vertices in MODEL_FACES.items():
        u0, v0, u1, v1 = rectangles[direction]
        pixels = ((u1, v0), (u0, v0), (u0, v1), (u1, v1))
        mapping = {vertex ^ mask: (16*x/sheet[0], 16*y/sheet[1])
                   for vertex, (x, y) in zip(model_vertices, pixels)}
        face, corners = next((side, order) for side, order in BLOCK_FACES.items()
                             if mapping.keys() == set(order))
        coords = [mapping[k] for k in corners]
        # Block faces store a diagonal and optional quarter turn.
        rotation = int(coords[0][0] != coords[1][0])
        i = -rotation % 4
        info = {"texture": texture, "uv": [*coords[i], *coords[(i+2) % 4]]}
        if rotation:
            info["rotation"] = 90
        faces[face] = info
    starts = [o + k*(p-inflate) for o, k, p in zip(origin, scale, position)]
    ends = [o + k*(p+s+inflate) for o, k, p, s in zip(origin, scale, position, size)]
    return {"from": list(map(min, starts, ends)), "to": list(map(max, starts, ends)),
            "faces": faces}


CHEST_SKINS = {
    "chest": "normal", "ender_chest": "ender", "trapped_chest": "trapped",
    "copper_chest": "copper", "exposed_copper_chest": "copper_exposed",
    "weathered_copper_chest": "copper_weathered", "oxidized_copper_chest": "copper_oxidized",
}
HEAD_SKINS = {
    "skeleton_skull": "skeleton/skeleton", "wither_skeleton_skull": "skeleton/wither_skeleton",
    "zombie_head": "zombie/zombie", "creeper_head": "creeper/creeper",
    "player_head": "player/slim/steve", "dragon_head": "enderdragon/dragon",
    "piglin_head": "piglin/piglin",
}
DYE = {
    "white": 0xf9fffe, "orange": 16351261, "magenta": 13061821, "light_blue": 3847130,
    "yellow": 16701501, "lime": 8439583, "pink": 15961002, "gray": 4673362,
    "light_gray": 0x9d9d97, "cyan": 1481884, "purple": 8991416, "blue": 3949738,
    "brown": 8606770, "green": 6192150, "red": 11546150, "black": 0x1d1d21,
}


def special_variants(block_name, state):
    block = block_name.removeprefix("waxed_")
    if block.endswith("copper_golem_statue"):
        oxidation = block.removesuffix("copper_golem_statue").rstrip("_") or "unaffected"
        return [({"facing": facing, "copper_golem_pose": pose},
                 f"special/statue/{oxidation}/{pose}", yaw)
                for pose in STATUE_POSES for facing, yaw in FACING_Y.items()]
    if block in CHEST_SKINS:
        halves = ("single",) if block == "ender_chest" else ("single", "left", "right")
        return [
            ({"facing": facing, **({} if block == "ender_chest" else {"type": half})},
             f"special/chest/{CHEST_SKINS[block]}/{half}", (yaw+180) % 360)
            for half in halves for facing, yaw in FACING_Y.items()
        ]
    if block == "shulker_box" or block.endswith("_shulker_box"):
        color = block.removesuffix("shulker_box").rstrip("_") or "undyed"
        return [({"facing": face}, f"special/shulker/{color}/{face}", 0)
                for face in ("up", "down", *FACING_Y)]
    if block.endswith("_banner") or block.replace("_wall_", "_") in HEAD_SKINS:
        wall = "_wall_" in block
        base = block.replace("_wall_", "_")
        kind = "banner" if base.endswith("_banner") else "head"
        material = base.removesuffix("_banner")
        name = f"special/{kind}/{material}/{'wall' if wall else 'floor'}"
        if wall:
            correction = 180 if kind == "banner" else 0
            return [({"facing": face}, name, (yaw+correction) % 360)
                    for face, yaw in FACING_Y.items()]
        return [({"rotation": str(step)}, name, step*22.5) for step in range(16)]
    return None


def chest(skin, half):
    # The untranslated ChestModel faces south. Left/right exclude the shared seam.
    x, width, latch_x, latch_width = {
        "single": (1, 14, 7, 2), "left": (0, 15, 0, 1), "right": (1, 15, 15, 1),
    }[half]
    parts = [entity_box((x, 0, 1), (width, 10, 14), (0, 19)),
             entity_box((x, 9, 1), (width, 5, 14), (0, 0)),
             entity_box((latch_x, 7, 15), (latch_width, 4, 1), (0, 0))]
    if half != "single":
        for part in parts:
            del part["faces"]["west" if half == "left" else "east"]
        skin += "_" + half
    return {"skin": "entity/chest/" + skin}, parts, False


def shulker(color, direction):
    skin = "entity/shulker/shulker" + ("" if color == "undyed" else "_" + color)
    shrink = 0.9995  # ShulkerBoxRenderer clearance from adjacent solid faces.
    layout = {"scale": (shrink, -shrink, -shrink), "origin": (8, 8+16*shrink, 8)}
    parts = [entity_box((-8, 8, -8), (16, 12, 16), (0, 0), **layout),
             entity_box((-8, 16, -8), (16, 8, 16), (0, 28), **layout)]
    # Compose Direction.getRotation() as intrinsic XYZ on the closed shell.
    angles = {
        "up": {}, "down": {"x": 180}, "south": {"x": 90},
        "north": {"x": 90, "y": 180}, "west": {"x": 90, "y": -90},
        "east": {"x": 90, "y": 90},
    }[direction]
    if angles:
        for part in parts:
            part["rotation"] = {"origin": (8, 8, 8), **angles}
    return {"skin": skin}, parts, False


def banner(color, placement):
    standing = placement == "floor"
    layout = {"scale": (2/3, -2/3, -2/3), "origin": (8, 0, 8)}
    y, z = (-44, 0) if standing else (-20.5, 10.5)
    wood = "entity/banner/banner_base"
    parts = [entity_box((-10, y, z-1), (20, 2, 2), (0, 42), texture=wood, **layout),
             entity_box((-10, y, z-2), (20, 40, 1), (0, 0), **layout)]
    # BannerFlagModel at rest (phase zero) leans around the crossbar pivot.
    parts[1]["rotation"] = {"axis": "x", "angle": -0.45,
                            "origin": (8, -2*y/3, 8-2*z/3)}
    if standing:
        parts.append(entity_box((-1, -42, -1), (2, 42, 2), (44, 0), texture=wood, **layout))
    return {"skin": f"generated/banner/{color}"}, parts, False


def banner_sprites(jar, tile):
    # Keep destinations for the 26.3 pattern registry and sources for the
    # colored flag faces so a saved pattern can reuse its banner's exact mesh.
    sprites = {"cloth/"+color: tile("generated/banner/"+color) for color in DYE}
    prefix = "data/minecraft/banner_pattern/"
    for path in sorted(jar.namelist()):
        if path.startswith(prefix) and path.endswith(".json"):
            asset = json.loads(jar.read(path))["asset_id"].removeprefix("minecraft:")
            sprites["pattern/"+path[len(prefix):-5]] = tile("entity/banner/"+asset)
    # Pre-1.20.5 schematic NBT uses short pattern IDs (BannerPatternFormatFix).
    legacy = {
        "b": "base", "bl": "square_bottom_left", "br": "square_bottom_right",
        "tl": "square_top_left", "tr": "square_top_right", "bs": "stripe_bottom",
        "ts": "stripe_top", "ls": "stripe_left", "rs": "stripe_right",
        "cs": "stripe_center", "ms": "stripe_middle", "drs": "stripe_downright",
        "dls": "stripe_downleft", "ss": "small_stripes", "cr": "cross",
        "sc": "straight_cross", "bt": "triangle_bottom", "tt": "triangle_top",
        "bts": "triangles_bottom", "tts": "triangles_top", "ld": "diagonal_left",
        "rd": "diagonal_up_right", "lud": "diagonal_up_left", "rud": "diagonal_right",
        "mc": "circle", "mr": "rhombus", "vh": "half_vertical",
        "hh": "half_horizontal", "vhr": "half_vertical_right", "hhb": "half_horizontal_bottom",
        "bo": "border", "cbo": "curly_border", "gra": "gradient",
        "gru": "gradient_up", "bri": "bricks", "glb": "globe",
        "cre": "creeper", "sku": "skull", "flo": "flower",
        "moj": "mojang", "pig": "piglin",
    }
    for short, name in legacy.items():
        sprites["pattern/"+short] = sprites["pattern/"+name]
    return sprites


def special_image(name, jar):
    if not name.startswith("generated/banner/"):
        return None
    color = DYE[name.rsplit("/", 1)[1]]
    def layer(name):
        path = f"assets/minecraft/textures/entity/banner/{name}.png"
        return Image.open(io.BytesIO(jar.read(path))).convert("RGBA")
    base, cloth = layer("banner_base"), layer("base")
    dye = Image.new("RGBA", cloth.size, (color >> 16, color >> 8 & 255, color & 255, 255))
    return Image.alpha_composite(base, ImageChops.multiply(cloth, dye))


def head(kind, placement):
    origin = (8, 4, 12) if placement == "wall" else (8, 0, 8)
    flip = (-1, -1, 1)
    if kind == "dragon_head":
        scale = (-0.75, -0.75, 0.75)
        layout = {"sheet": (256, 256), "origin": (origin[0], origin[1]+7.986666, origin[2]),
                  "scale": scale}
        parts = [entity_box((-6, -1, -24), (12, 5, 16), (176, 44), **layout),
                 entity_box((-8, -8, -10), (16, 16, 16), (112, 30), **layout)]
        for x in (-5, 3):
            parts.extend((entity_box((x, -12, -4), (2, 4, 6), (0, 0), mirror=x<0, **layout),
                          entity_box((x, -3, -22), (2, 2, 4), (112, 0), mirror=x<0, **layout)))
        jaw = entity_box((-6, 4, -24), (12, 4, 16), (176, 65), **layout)
        jaw["rotation"] = {"axis": "x", "angle": -math.degrees(0.2),
                           "origin": (origin[0], layout["origin"][1]-3, origin[2]-6)}
        parts.append(jaw)
    elif kind == "piglin_head":
        layout = {"origin": origin, "scale": flip}
        parts = [entity_box((-5, -8, -4), (10, 8, 8), (0, 0), **layout),
                 entity_box((-2, -4, -5), (4, 4, 1), (31, 1), **layout),
                 entity_box((2, -2, -5), (1, 2, 1), (2, 4), **layout),
                 entity_box((-3, -2, -5), (1, 2, 1), (2, 0), **layout)]
        for sign, u in ((1, 51), (-1, 39)):
            ear_x = sign*4.5
            part = entity_box((ear_x-(sign<0), -6, -2), (1, 5, 4), (u, 6), **layout)
            part["rotation"] = {"axis": "z", "angle": -sign*math.degrees(0.7),
                                "origin": (origin[0]-ear_x, origin[1]+6, origin[2])}
            parts.append(part)
    else:
        humanoid = kind in ("player_head", "zombie_head")
        layout = {"sheet": (64, 64 if humanoid else 32), "origin": origin, "scale": flip}
        parts = [entity_box((-4, -8, -4), (8, 8, 8), (0, 0), **layout)]
        if humanoid:
            parts.append(entity_box((-4, -8, -4), (8, 8, 8), (32, 0), inflate=0.25, **layout))
    return {"skin": "entity/"+HEAD_SKINS[kind]}, parts, False


# Closed, static CopperGolemModel poses. Each entry gives the entity-box center,
# dimensions, UV origin, inflation and XYZ rotation in degrees about its center.
STATUE_POSES = {
    "standing": [
        ((0, -8, 0), (8, 6, 6), (0, 15), 0, (0, 0, 0)),
        ((0, -13.5, 0), (8, 5, 10), (0, 0), 0.015, (0, 0, 0)),
        ((0, -11.5, -5), (2, 3, 2), (56, 0), 0, (0, 0, 0)),
        ((0, -18, 0), (2, 4, 2), (37, 8), -0.015, (0, 0, 0)),
        ((0, -22, 0), (4, 4, 4), (37, 0), -0.015, (0, 0, 0)),
        ((-5.5, -7, 0), (3, 10, 4), (36, 16), 0, (0, 0, 0)),
        ((5.5, -7, 0), (3, 10, 4), (50, 16), 0, (0, 0, 0)),
        ((-2, -2.5, 0), (4, 5, 4), (0, 27), 0, (0, 0, 0)),
        ((2, -2.5, 0), (4, 5, 4), (16, 27), 0, (0, 0, 0)),
    ],
    "running": [
        ((-0.2144, -7.9231, -0.1708), (8, 6, 6), (0, 15), 0, (-6.8984, 0.3667, -4.4633)),
        ((-0.364, -13.2, -1.8), (8, 5, 10), (0, 0), 0, (0, 0, 0)),
        ((-0.384, -11.2, -6.8), (2, 3, 2), (56, 0), 0, (0, 0, 0)),
        ((-0.384, -17.7, -1.8), (2, 4, 2), (37, 8), -0.015, (0, 0, 0)),
        ((-0.364, -21.7, -1.8), (4, 4, 4), (37, 0), -0.015, (0, 0, 0)),
        ((-5.916, -9.1277, 1.6415), (3, 10, 4), (36, 16), 0, (-57.502, 0, 0)),
        ((5.4684, -8.568, -2.8985), (3, 10, 4), (50, 16), 0, (49.9333, 3.0653, -2.5726)),
        ((-1.872, -2.7603, -2.1536), (4, 5, 4), (0, 27), 0, (50.002, 0, 0)),
        ((1.848, -3.3029, 1.6971), (4, 5, 4), (16, 27), 0, (-45.0001, 0, 0)),
    ],
    "sitting": [
        ((0, -6.5, 0.8), (6, 1, 6), (3, 19), 0, (0, 0, 0)),
        ((0, -3, 1.8), (8, 6, 6), (0, 15), 0, (0, 0, 0)),
        ((0, -4, -2.7), (8, 6, 3), (3, 18), 0, (0, 0, 179.9996)),
        ((0, -14, -0.175), (2, 4, 2), (37, 8), -0.015, (0, 0, 0)),
        ((0, -18, -0.175), (4, 4, 4), (37, 0), -0.015, (0, 0, 0)),
        ((0, -9.5, -0.2), (8, 5, 10), (0, 0), 0, (0, 0, 0)),
        ((0, -7.5, -5.2), (2, 3, 2), (56, 0), 0, (0, 0, 0)),
        ((-5.575, -5.2693, -1.6356), (3, 10, 4), (36, 16), 0, (35.002, 0, 0)),
        ((5.575, -5.2694, -1.6357), (3, 10, 4), (50, 16), 0, (35.002, 0, 0)),
        ((-2.05, -2, -4.475), (4, 5, 4), (0, 27), 0, (90.0002, 0, 0)),
        ((2.05, -2, -4.475), (4, 5, 4), (16, 27), 0, (90.0002, 0, 0)),
    ],
    "star": [
        ((0, -8, 0), (8, 6, 6), (0, 15), 0, (0, 0, 0)),
        ((0, -13.5, 0), (8, 5, 10), (0, 0), 0, (0, 0, 0)),
        ((0, -11.5, -5), (2, 3, 2), (56, 0), 0, (0, 0, 0)),
        ((0, -18, 0), (2, 4, 2), (37, 8), -0.015, (0, 0, 0)),
        ((0, -22, 0), (4, 4, 4), (37, 0), -0.015, (0, 0, 0)),
        ((-3, -10, 0), (3, 10, 4), (36, 16), 0, (0, 0, 110.0022)),
        ((3, -10, 0), (3, 10, 4), (50, 16), 0, (0, 0, -110.0022)),
        ((-2.65, -3, 0.01), (4, 5, 4), (0, 27), 0, (0, 0, 15)),
        ((2.65, -3, 0), (4, 5, 4), (16, 27), 0, (0, 0, -15)),
    ],
}


def statue(oxidation, pose):
    texture = "entity/copper_golem/copper_golem" + ("" if oxidation == "unaffected" else "_"+oxidation)
    parts = []
    for center, size, uv, inflate, angles in STATUE_POSES[pose]:
        position = tuple(c-n/2 for c, n in zip(center, size))
        box = entity_box(position, size, uv, origin=(8, 0, 8), scale=(-1, -1, 1), inflate=inflate)
        if any(angles):
            x, y, z = center
            box["rotation"] = {"origin": (8-x, -y, 8+z), **dict(zip("xyz", angles))}
        parts.append(box)
    return {"skin": texture}, parts, False


@cache
def special_model(name):
    if not name.startswith("special/"):
        return None
    fields = name.split("/")
    handlers = {"chest": chest, "shulker": shulker, "banner": banner, "head": head, "statue": statue}
    if len(fields) == 4 and fields[1] in handlers:
        return handlers[fields[1]](fields[2], fields[3])
    return None
