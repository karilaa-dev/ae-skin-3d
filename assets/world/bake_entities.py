"""Pack entity skins and vanilla 26.4 entity models into entities.png, entities.json,
entity-models.bin.gz, and paintings.json.

Usage: python bake_entities.py path/to/26.4-client.jar path/to/26.4-server.jar
(requires Pillow and JDK 25 on PATH).
"""
import base64
import gzip
import io
import json
import math
import os
import struct
import subprocess
import sys
import xml.etree.ElementTree as ET
import zipfile
from pathlib import Path
from tempfile import TemporaryDirectory

from PIL import Image

DEST = Path(__file__).resolve().parent
MODELS = DEST.parent / "Models"
client_path = Path(sys.argv[1]).resolve()
server_path = Path(sys.argv[2])
archive = zipfile.ZipFile(client_path)

# Dump every vanilla 26.4 ModelLayerLocation via DumpEntities.java.
with TemporaryDirectory() as tmp:
    with zipfile.ZipFile(server_path) as server:
        lib_jars = [
            server.extract(n, tmp)
            for n in server.namelist()
            if n.startswith("META-INF/libraries/") and n.endswith(".jar")
        ]
    dumped_path = Path(tmp) / "entity_layers.json"
    cp = os.pathsep.join([str(client_path), *lib_jars])
    subprocess.run(
        ["java", "-cp", cp, str(DEST / "DumpEntities.java"), str(dumped_path)],
        cwd=tmp,
        check=True,
    )
    VANILLA_LAYERS = json.loads(dumped_path.read_text())

# Textures to pack: key -> (kind, model_ref, image, orig_size, crop_offset)
# kind: "techne", "vanilla", or "painting"
sprites = {}


def add_techne(key, model, texture=None, overlay=None):
    template = ET.parse(MODELS / (model + ".xml"))
    size = tuple(map(int, template.findtext(".//TextureSize").split(",")))
    if texture:
        raw = archive.read(f"assets/minecraft/textures/entity/{texture}.png")
    else:
        raw = base64.b64decode(template.findtext(".//DefaultTexture"))
    image = Image.open(io.BytesIO(raw)).convert("RGBA").crop((0, 0, *size))
    if overlay:
        layer = archive.read(f"assets/minecraft/textures/entity/{overlay}.png")
        image.alpha_composite(Image.open(io.BytesIO(layer)).convert("RGBA"))
    sprites[key] = ("techne", model, image, image.size, (0, 0))


def add_vanilla(key, layer_name, texture, overlay=None):
    assert layer_name in VANILLA_LAYERS, f"Missing vanilla layer {layer_name}"
    raw = archive.read(f"assets/minecraft/textures/entity/{texture}.png")
    image = Image.open(io.BytesIO(raw)).convert("RGBA")
    if overlay:
        layer = archive.read(f"assets/minecraft/textures/entity/{overlay}.png")
        image.alpha_composite(Image.open(io.BytesIO(layer)).convert("RGBA"))
    ow, oh = image.size
    alpha = image.getchannel("A")
    sx0, sy0, sx1, sy1 = ow, oh, 0, 0
    for part in VANILLA_LAYERS[layer_name]:
        for _, uvs in part["quads"]:
            us = [u * ow for u, _ in uvs]
            vs = [v * oh for _, v in uvs]
            qx0 = max(0, math.floor(min(us) + 1e-4))
            qx1 = min(ow, math.ceil(max(us) - 1e-4))
            qy0 = max(0, math.floor(min(vs) + 1e-4))
            qy1 = min(oh, math.ceil(max(vs) - 1e-4))
            if qx0 < qx1 and qy0 < qy1 and alpha.crop((qx0, qy0, qx1, qy1)).getbbox() is not None:
                sx0 = min(sx0, qx0)
                sy0 = min(sy0, qy0)
                sx1 = max(sx1, qx1)
                sy1 = max(sy1, qy1)
    if sx0 >= sx1 or sy0 >= sy1:
        cropped = image.crop((0, 0, 1, 1))
        offset = (0, 0)
    else:
        cropped = image.crop((sx0, sy0, sx1, sy1))
        offset = (sx0, sy0)
    sprites[key] = ("vanilla", layer_name, cropped, (ow, oh), offset)


# Keep armor stand + humanoid armor layers on their Techne templates for full Pose/ShowArms support.
add_techne("armor_stand", "Entities/Armor Stand", "armorstand/armorstand")
for kind in ("chainmail", "copper", "diamond", "gold", "iron", "leather", "netherite", "turtle_scute"):
    add_techne("armor/" + kind, "Players/Steve (Minimal)", "equipment/humanoid/" + kind)
    if kind != "turtle_scute":
        add_techne("leggings/" + kind, "Players/Steve (Minimal)", "equipment/humanoid_leggings/" + kind)

# All vanilla 26.4 mobs and non-Techne entities.
VANILLA_SPECS = [
    ("allay", "allay#main", "allay/allay"),
    ("armadillo", "armadillo#main", "armadillo/armadillo"),
    ("axolotl", "axolotl#main", "axolotl/axolotl_lucy"),
    ("axolotl/wild", "axolotl#main", "axolotl/axolotl_wild"),
    ("axolotl/gold", "axolotl#main", "axolotl/axolotl_gold"),
    ("axolotl/cyan", "axolotl#main", "axolotl/axolotl_cyan"),
    ("axolotl/blue", "axolotl#main", "axolotl/axolotl_blue"),
    ("bat", "bat#main", "bat/bat"),
    ("bee", "bee#main", "bee/bee"),
    ("blaze", "blaze#main", "blaze/blaze"),
    ("bogged", "bogged#main", "skeleton/bogged"),
    ("bogged_outer", "bogged#outer", "skeleton/bogged_overlay"),
    ("breeze", "breeze#main", "breeze/breeze"),
    ("camel", "camel#main", "camel/camel"),
    ("camel_husk", "camel#main", "camel/camel_husk"),
    ("cat", "cat#main", "cat/cat_tabby"),
    ("cave_spider", "cave_spider#main", "spider/cave_spider"),
    ("chicken", "chicken#main", "chicken/chicken_temperate"),
    ("chicken/cold", "cold_chicken#main", "chicken/chicken_cold"),
    ("chicken/warm", "chicken#main", "chicken/chicken_warm"),
    ("cod", "cod#main", "fish/cod"),
    ("copper_golem", "copper_golem#main", "copper_golem/copper_golem"),
    ("copper_golem/exposed", "copper_golem#main", "copper_golem/copper_golem_exposed"),
    ("copper_golem/weathered", "copper_golem#main", "copper_golem/copper_golem_weathered"),
    ("copper_golem/oxidized", "copper_golem#main", "copper_golem/copper_golem_oxidized"),
    ("cow", "cow#main", "cow/cow_temperate"),
    ("cow/cold", "cold_cow#main", "cow/cow_cold"),
    ("cow/warm", "warm_cow#main", "cow/cow_warm"),
    ("creaking", "creaking#main", "creaking/creaking"),
    ("creeper", "creeper#main", "creeper/creeper"),
    ("dolphin", "dolphin#main", "dolphin/dolphin"),
    ("donkey", "donkey#main", "horse/donkey"),
    ("drowned", "drowned#main", "zombie/drowned"),
    ("drowned_outer", "drowned#outer", "zombie/drowned_outer_layer"),
    ("elder_guardian", "elder_guardian#main", "guardian/guardian_elder"),
    ("end_crystal", "end_crystal#main", "end_crystal/end_crystal"),
    ("ender_dragon", "ender_dragon#main", "enderdragon/dragon"),
    ("enderman", "enderman#main", "enderman/enderman"),
    ("endermite", "endermite#main", "endermite/endermite"),
    ("evoker", "evoker#main", "illager/evoker"),
    ("fox", "fox#main", "fox/fox"),
    ("fox/snow", "fox#main", "fox/fox_snow"),
    ("frog", "frog#main", "frog/frog_temperate"),
    ("frog/cold", "frog#main", "frog/frog_cold"),
    ("frog/warm", "frog#main", "frog/frog_warm"),
    ("frostbite", "frostbite#main", "zombie/frostbite"),
    ("frostbite_outer", "frostbite#outer", "zombie/frostbite_outer_layer"),
    ("ghast", "ghast#main", "ghast/ghast"),
    ("giant", "giant#main", "zombie/zombie"),
    ("glow_squid", "glow_squid#main", "squid/glow_squid"),
    ("goat", "goat#main", "goat/goat"),
    ("guardian", "guardian#main", "guardian/guardian"),
    ("happy_ghast", "happy_ghast#main", "ghast/happy_ghast"),
    ("happy_ghast_baby", "happy_ghast_baby#main", "ghast/happy_ghast_baby"),
    ("hoglin", "hoglin#main", "hoglin/hoglin"),
    ("horse", "horse#main", "horse/horse_brown"),
    ("horse/white", "horse#main", "horse/horse_white"),
    ("horse/creamy", "horse#main", "horse/horse_creamy"),
    ("horse/chestnut", "horse#main", "horse/horse_chestnut"),
    ("horse/black", "horse#main", "horse/horse_black"),
    ("horse/gray", "horse#main", "horse/horse_gray"),
    ("horse/darkbrown", "horse#main", "horse/horse_darkbrown"),
    ("husk", "husk#main", "zombie/husk"),
    ("illusioner", "illusioner#main", "illager/illusioner"),
    ("iron_golem", "iron_golem#main", "iron_golem/iron_golem"),
    ("leash_knot", "leash_knot#main", "lead_knot/lead_knot"),
    ("llama", "llama#main", "llama/llama_creamy"),
    ("llama/white", "llama#main", "llama/llama_white"),
    ("llama/brown", "llama#main", "llama/llama_brown"),
    ("llama/gray", "llama#main", "llama/llama_gray"),
    ("magma_cube", "magma_cube#main", "slime/magmacube"),
    ("minecart", "minecart#main", "minecart/minecart"),
    ("mooshroom", "mooshroom#main", "cow/mooshroom_red"),
    ("mooshroom/brown", "mooshroom#main", "cow/mooshroom_brown"),
    ("mule", "mule#main", "horse/mule"),
    ("nautilus", "nautilus#main", "nautilus/nautilus"),
    ("ocelot", "ocelot#main", "cat/ocelot"),
    ("panda", "panda#main", "panda/panda"),
    ("panda/aggressive", "panda#main", "panda/panda_aggressive"),
    ("panda/brown", "panda#main", "panda/panda_brown"),
    ("panda/lazy", "panda#main", "panda/panda_lazy"),
    ("panda/playful", "panda#main", "panda/panda_playful"),
    ("panda/weak", "panda#main", "panda/panda_weak"),
    ("panda/worried", "panda#main", "panda/panda_worried"),
    ("parched", "parched#main", "skeleton/parched"),
    ("parrot", "parrot#main", "parrot/parrot_red_blue"),
    ("parrot/blue", "parrot#main", "parrot/parrot_blue"),
    ("parrot/green", "parrot#main", "parrot/parrot_green"),
    ("parrot/yellow_blue", "parrot#main", "parrot/parrot_yellow_blue"),
    ("parrot/grey", "parrot#main", "parrot/parrot_grey"),
    ("phantom", "phantom#main", "phantom/phantom"),
    ("pig", "pig#main", "pig/pig_temperate"),
    ("pig/cold", "cold_pig#main", "pig/pig_cold"),
    ("pig/warm", "pig#main", "pig/pig_warm"),
    ("piglin", "piglin#main", "piglin/piglin"),
    ("piglin_brute", "piglin_brute#main", "piglin/piglin_brute"),
    ("pillager", "pillager#main", "illager/pillager"),
    ("polar_bear", "polar_bear#main", "bear/polarbear"),
    ("pufferfish", "pufferfish_big#main", "fish/pufferfish"),
    ("rabbit", "rabbit#main", "rabbit/rabbit_brown"),
    ("rabbit/white", "rabbit#main", "rabbit/rabbit_white"),
    ("rabbit/black", "rabbit#main", "rabbit/rabbit_black"),
    ("rabbit/gold", "rabbit#main", "rabbit/rabbit_gold"),
    ("rabbit/salt", "rabbit#main", "rabbit/rabbit_salt"),
    ("rabbit/white_splotched", "rabbit#main", "rabbit/rabbit_white_splotched"),
    ("ravager", "ravager#main", "illager/ravager"),
    ("salmon", "salmon#main", "fish/salmon"),
    ("sheep", "sheep#main", "sheep/sheep"),
    ("sheep_wool", "sheep#wool", "sheep/sheep_wool"),
    ("shulker", "shulker#main", "shulker/shulker"),
    ("shulker_bullet", "shulker_bullet#main", "shulker/spark"),
    ("silverfish", "silverfish#main", "silverfish/silverfish"),
    ("skeleton", "skeleton#main", "skeleton/skeleton"),
    ("skeleton_horse", "skeleton_horse#main", "horse/horse_skeleton"),
    ("slime", "slime#main", "slime/slime"),
    ("slime_outer", "slime#outer", "slime/slime"),
    ("sniffer", "sniffer#main", "sniffer/sniffer"),
    ("snow_golem", "snow_golem#main", "snow_golem/snow_golem"),
    ("spider", "spider#main", "spider/spider"),
    ("squid", "squid#main", "squid/squid"),
    ("stray", "stray#main", "skeleton/stray"),
    ("stray_outer", "stray#outer", "skeleton/stray_overlay"),
    ("strider", "strider#main", "strider/strider"),
    ("sulfur_cube", "sulfur_cube#main", "sulfur_cube/sulfur_cube_outer"),
    ("tadpole", "tadpole#main", "tadpole/tadpole"),
    ("trader_llama", "trader_llama#main", "llama/llama_creamy"),
    ("tropical_fish", "tropical_fish_small#main", "fish/tropical_a"),
    ("turtle", "turtle#main", "turtle/turtle"),
    ("vex", "vex#main", "illager/vex"),
    ("vindicator", "vindicator#main", "illager/vindicator"),
    ("wandering_trader", "wandering_trader#main", "wandering_trader/wandering_trader"),
    ("warden", "warden#main", "warden/warden"),
    ("witch", "witch#main", "witch/witch"),
    ("wither", "wither#main", "wither/wither"),
    ("wither_skeleton", "wither_skeleton#main", "skeleton/wither_skeleton"),
    ("wolf", "wolf#main", "wolf/wolf"),
    ("zoglin", "zoglin#main", "hoglin/zoglin"),
    ("zombie", "zombie#main", "zombie/zombie"),
    ("zombie_horse", "zombie_horse#main", "horse/horse_zombie"),
    ("zombie_nautilus", "zombie_nautilus#main", "nautilus/zombie_nautilus"),
    ("zombie_villager", "zombie_villager#main", "zombie_villager/zombie_villager"),
    ("zombified_piglin", "zombified_piglin#main", "piglin/zombified_piglin"),
]

for key, layer_name, texture in VANILLA_SPECS:
    add_vanilla(key, layer_name, texture)

for variant in ("desert", "jungle", "plains", "savanna", "snow", "swamp", "taiga"):
    add_vanilla("villager/" + variant, "villager#main", "villager/villager", f"villager/type/{variant}")
    add_vanilla(
        "zombie_villager/" + variant,
        "zombie_villager#main",
        "zombie_villager/zombie_villager",
        f"zombie_villager/type/{variant}",
    )

for variant in ("oak", "spruce", "birch", "jungle", "acacia", "dark_oak", "mangrove", "cherry", "pale_oak", "poplar"):
    add_vanilla(variant + "_boat", f"boat/{variant}#main", "boat/" + variant)
    add_vanilla(variant + "_chest_boat", f"chest_boat/{variant}#main", "chest_boat/" + variant)
add_vanilla("bamboo_raft", "boat/bamboo#main", "boat/bamboo")
add_vanilla("bamboo_chest_raft", "chest_boat/bamboo#main", "chest_boat/bamboo")

for variant in ("all_black", "black", "british_shorthair", "calico", "jellie", "persian", "ragdoll", "red", "siamese", "tabby", "white"):
    add_vanilla("cat/" + variant, "cat#main", "cat/cat_" + variant)
for variant in ("ashen", "black", "chestnut", "rusty", "snowy", "spotted", "striped", "woods"):
    add_vanilla("wolf/" + variant, "wolf#main", "wolf/wolf_" + variant)

DYE_COLORS = (
    "white", "orange", "magenta", "light_blue", "yellow", "lime", "pink", "gray",
    "light_gray", "cyan", "purple", "blue", "brown", "green", "red", "black",
)
for color in DYE_COLORS:
    add_vanilla("harness/" + color, "happy_ghast_harness#main", f"equipment/happy_ghast_body/{color}_harness")
    add_vanilla("shulker/" + color, "shulker#main", f"shulker/shulker_{color}")

# A hanging painting saves its center in Pos and its dimensions in the variant registry.
paintings = {}
for path in sorted(archive.namelist()):
    if not path.startswith("data/minecraft/painting_variant/") or not path.endswith(".json"):
        continue
    variant = json.loads(archive.read(path))
    name = variant["asset_id"].removeprefix("minecraft:")
    key = "painting/" + name
    texture = archive.read(f"assets/minecraft/textures/painting/{name}.png")
    art = Image.open(io.BytesIO(texture)).convert("RGBA")
    blocks = [variant["width"], variant["height"]]
    sprites[key] = ("painting", None, art, art.size, (0, 0))
    paintings[Path(path).stem] = [key, blocks]
back = archive.read("assets/minecraft/textures/painting/back.png")
back_im = Image.open(io.BytesIO(back)).convert("RGBA")
sprites["painting/back"] = ("painting", None, back_im, back_im.size, (0, 0))
paintings["_back"] = ["painting/back", [1, 1]]

# Deduplicate identical images (e.g., slime + slime_outer share slime.png).
unique_images = []
image_by_bytes = {}
sprite_image_id = {}
for key, (kind, ref, image, orig_size, offset) in sorted(sprites.items()):
    sig = (image.size, image.tobytes())
    if sig not in image_by_bytes:
        image_by_bytes[sig] = len(unique_images)
        unique_images.append(image)
    sprite_image_id[key] = image_by_bytes[sig]

# Pack tallest unique images first so the combined blocks+entities+signs atlas stays <= 2048x2048.
blocks_w = Image.open(DEST / "blocks.png").width
signs_w = Image.open(DEST / "signs.png").width
width = 2048 - blocks_w - signs_w
x = y = row = 0
rects = [None] * len(unique_images)
for img_id in sorted(range(len(unique_images)), key=lambda i: (-unique_images[i].height, -unique_images[i].width, i)):
    im = unique_images[img_id]
    if x + im.width > width:
        x, y, row = 0, y + row, 0
    rects[img_id] = [x, y, im.width, im.height]
    row = max(row, im.height)
    x += im.width
height = y + row
if height > 2048:
    raise ValueError(f"Packed entity sheet {width}x{height} exceeds 2048 limit")

sheet = Image.new("RGBA", (width, height))
for img_id, rect in enumerate(rects):
    sheet.paste(unique_images[img_id], tuple(rect[:2]))
sheet.save(DEST / "entities.png", optimize=True)

# Special anchor Y (model-space Y that aligns to entity feet/Pos) and heading offsets.
def layer_transform_params(layer_name):
    if layer_name.startswith(("boat/", "chest_boat/")):
        return 0.375, 90.0
    if layer_name == "minecart#main":
        return 0.375, 0.0
    if layer_name == "phantom#main":
        return 0.1875, 0.0
    if layer_name in ("leash_knot#main", "shulker_bullet#main", "end_crystal#main"):
        return 0.0, 0.0
    if layer_name == "ender_dragon#main":
        return 1.5, 180.0
    return 1.5, 0.0


# Build deduplicated binary vanilla model table.
used_layers = sorted({ref for (kind, ref, _, _, _) in sprites.values() if kind == "vanilla"})
layer_ids = {}
model_records = bytearray()
model_records += struct.pack("<H", len(used_layers))

for idx, layer_name in enumerate(used_layers):
    layer_ids[layer_name] = idx
    parts = VANILLA_LAYERS[layer_name]
    anchor_y, yaw_offset = layer_transform_params(layer_name)
    # Compute visual height in blocks from model Y extent.
    min_y = min(p[1] for part in parts for pts, _ in part["quads"] for p in pts)
    max_y = max(p[1] for part in parts for pts, _ in part["quads"] for p in pts)
    height_blocks = max(0.25, max_y - min_y)
    model_records += struct.pack("<fffH", anchor_y, height_blocks, yaw_offset, len(parts))
    for part in parts:
        flags = (1 if part["head"] else 0) | (2 if part.get("thin") else 0)
        px, py, pz = part["pivot"]
        quads = part["quads"]
        model_records += struct.pack("<BfffH", flags, px, py, pz, len(quads))
        for pts, uvs in quads:
            # Positions in 1/1024 blocks (range ±32 blocks); UVs in 1/65535 normalized sheet coords.
            p_vals = [max(-32767, min(32767, round(c * 1024.0))) for pt in pts for c in pt]
            uv_vals = [max(0, min(65535, round(c * 65535.0))) for uv in uvs for c in uv]
            model_records += struct.pack("<12h8H", *p_vals, *uv_vals)

(DEST / "entity-models.bin.gz").write_bytes(gzip.compress(bytes(model_records), mtime=0))

techne_manifest = {}
vanilla_manifest = {}
for key, (kind, ref, image, orig_size, offset) in sorted(sprites.items()):
    rect = rects[sprite_image_id[key]]
    if kind == "techne":
        techne_manifest[key] = [ref, rect]
    elif kind == "vanilla":
        vanilla_manifest[key] = [layer_ids[ref], rect, [orig_size[0], orig_size[1], offset[0], offset[1]]]

(DEST / "entities.json").write_text(
    json.dumps({"techne": techne_manifest, "vanilla": vanilla_manifest}, sort_keys=True) + "\n"
)
art = {name: [rects[sprite_image_id[key]], blocks] for name, (key, blocks) in paintings.items()}
(DEST / "paintings.json").write_text(json.dumps(art, sort_keys=True) + "\n")

print(
    f"Packed {len(unique_images)} unique textures ({len(techne_manifest)} techne, "
    f"{len(vanilla_manifest)} vanilla, {len(paintings)} paintings) into {width}x{height}, "
    f"{len(used_layers)} vanilla models ({len(gzip.compress(bytes(model_records), mtime=0))} bytes gz)"
)
