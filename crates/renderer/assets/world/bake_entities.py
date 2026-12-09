"""Pack entity skins for the bundled Techne models. Usage: python bake_entities.py client.jar"""
import base64
import io
import json
import sys
import xml.etree.ElementTree as ET
import zipfile
from pathlib import Path

from PIL import Image

DEST = Path(__file__).resolve().parent
MODELS = DEST.parent / "Models"
archive = zipfile.ZipFile(sys.argv[1])
sprites = {}


def add(key, model, texture=None, overlay=None):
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
    sprites[key] = model, image


for key, model, texture in [
    ("armor_stand", "Entities/Armor Stand", "armorstand/armorstand"),
    ("bat", "Mobs/Bat", None),
    ("blaze", "Mobs/Blaze", "blaze/blaze"),
    ("cat", "Mobs/Ocelot", "cat/cat_tabby"),
    ("cave_spider", "Mobs/Spider", "spider/cave_spider"),
    ("chicken", "Mobs/Chicken", "chicken/chicken_temperate"),
    ("cow", "Mobs/Cow", None),
    ("creeper", "Mobs/Creeper", "creeper/creeper"),
    ("drowned", "Players/Steve", "zombie/drowned"),
    ("elder_guardian", "Mobs/Guardian", "guardian/guardian_elder"),
    ("end_crystal", "Entities/Ender Crystal", None),
    ("ender_dragon", "Mobs/Dragon", "enderdragon/dragon"),
    ("enderman", "Mobs/Enderman", "enderman/enderman"),
    ("endermite", "Mobs/EnderMite", "endermite/endermite"),
    ("frostbite", "Players/Steve", "zombie/frostbite"),
    ("ghast", "Mobs/Ghast", None),
    ("glow_squid", "Mobs/Squid", "squid/glow_squid"),
    ("guardian", "Mobs/Guardian", "guardian/guardian"),
    ("horse", "Mobs/Horse", None),
    ("husk", "Players/Steve", "zombie/husk"),
    ("iron_golem", "Mobs/Iron Golem", "iron_golem/iron_golem"),
    ("leash_knot", "Entities/Leash Knot", None),
    ("magma_cube", "Mobs/Magma Cube", "slime/magmacube"),
    ("minecart", "Entities/Minecart", "minecart/minecart"),
    ("ocelot", "Mobs/Ocelot", "cat/ocelot"),
    ("pig", "Mobs/Pig", None),
    ("rabbit", "Mobs/Rabbit", None),
    ("sheep", "Mobs/Sheep", "sheep/sheep"),
    ("sheep_wool", "Mobs/Sheep (Wool)", "sheep/sheep_wool"),
    ("shulker", "Mobs/Shulker", "shulker/shulker"),
    ("shulker_bullet", "Mobs/Shulker Bullet", "shulker/spark"),
    ("silverfish", "Mobs/Silverfish", "silverfish/silverfish"),
    ("skeleton", "Mobs/Skeleton", "skeleton/skeleton"),
    ("slime", "Mobs/Slime", "slime/slime"),
    ("snow_golem", "Mobs/SnowMan", "snow_golem/snow_golem"),
    ("spider", "Mobs/Spider", "spider/spider"),
    ("squid", "Mobs/Squid", "squid/squid"),
    ("stray", "Mobs/Skeleton", "skeleton/stray"),
    ("witch", "Mobs/Witch", None),
    ("wither", "Mobs/Wither", "wither/wither"),
    ("wither_skeleton", "Mobs/Skeleton", "skeleton/wither_skeleton"),
    ("wolf", "Mobs/Wolf", "wolf/wolf"),
    ("zombie", "Players/Steve", "zombie/zombie"),
    ("zombie_villager", "Mobs/Zombie Villager", None),
]:
    add(key, model, texture)

for variant in ("desert", "jungle", "plains", "savanna", "snow", "swamp", "taiga"):
    add("villager/" + variant, "Mobs/Villager", "villager/villager", f"villager/type/{variant}")
for variant in ("oak", "spruce", "birch", "jungle", "acacia", "dark_oak", "mangrove", "cherry", "pale_oak", "poplar"):
    add(variant + "_boat", "Entities/Boat", "boat/" + variant)
for variant in ("all_black", "black", "british_shorthair", "calico", "jellie", "persian", "ragdoll", "red", "siamese", "tabby", "white"):
    add("cat/" + variant, "Mobs/Ocelot", "cat/cat_" + variant)
for variant in ("ashen", "black", "chestnut", "rusty", "snowy", "spotted", "striped", "woods"):
    add("wolf/" + variant, "Mobs/Wolf", "wolf/wolf_" + variant)
for kind in ("chainmail", "copper", "diamond", "gold", "iron", "leather", "netherite", "turtle_scute"):
    add("armor/" + kind, "Players/Steve (Minimal)", "equipment/humanoid/" + kind)
    if kind != "turtle_scute":
        add("leggings/" + kind, "Players/Steve (Minimal)", "equipment/humanoid_leggings/" + kind)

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
    sprites[key] = None, art
    paintings[Path(path).stem] = [key, blocks]
back = archive.read("assets/minecraft/textures/painting/back.png")
sprites["painting/back"] = None, Image.open(io.BytesIO(back)).convert("RGBA")
paintings["_back"] = ["painting/back", [1, 1]]

# Pack tallest images first so the combined world atlas also fits small GPUs.
width = Image.open(DEST / "blocks.png").width
x = y = row = 0
regions = {}
for key, (model, image) in sorted(sprites.items(), key=lambda p: (-p[1][1].height, p[0])):
    if x + image.width > width:
        x, y, row = 0, y + row, 0
    regions[key] = [model, [x, y, *image.size]]
    row = max(row, image.height)
    x += image.width
sheet = Image.new("RGBA", (width, y + row))
for key, (_, rect) in regions.items():
    sheet.paste(sprites[key][1], tuple(rect[:2]))
sheet.save(DEST / "entities.png", optimize=True)
skins = {key: entry for key, entry in regions.items() if entry[0] is not None}
(DEST / "entities.json").write_text(json.dumps(skins, sort_keys=True) + "\n")
art = {name: [regions[key][1], blocks] for name, (key, blocks) in paintings.items()}
(DEST / "paintings.json").write_text(json.dumps(art, sort_keys=True) + "\n")
