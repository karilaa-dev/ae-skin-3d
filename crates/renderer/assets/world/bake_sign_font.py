"""Bake the vanilla bitmap providers used for sign text. Pass the 26.3 client JAR."""
import gzip
import io
import json
import struct
import sys
from pathlib import Path
from zipfile import ZipFile

from PIL import Image, ImageChops, ImageFilter

out = Path(__file__).resolve().parent
width = 608
glyphs = {}
with ZipFile(sys.argv[1]) as jar:
    definition = json.loads(jar.read("assets/minecraft/font/include/default.json"))
    for provider in definition["providers"]:
        if provider["type"] != "bitmap":
            continue
        name = provider["file"].split(":", 1)[-1]
        image = Image.open(io.BytesIO(jar.read("assets/minecraft/textures/" + name))).convert("RGBA")
        rows = provider["chars"]
        cw, ch = image.width // len(rows[0]), image.height // len(rows)
        assert ch == provider.get("height", 8)
        for row, chars in enumerate(rows):
            for col, char in enumerate(chars):
                if char == "\0" or char in glyphs:
                    continue
                rect = (col * cw, row * ch, (col + 1) * cw, (row + 1) * ch)
                mask = image.crop(rect).getchannel("A")
                bounds = mask.getbbox()
                if bounds:
                    glyphs[char] = (mask.crop((0, 0, bounds[2], ch)), provider["ascent"])

# The default font draws a hollow replacement glyph for uncovered code points.
missing = Image.new("L", (5, 8), 255)
missing.paste(0, (1, 1, 4, 7))
glyphs.setdefault("\ufffd", (missing, 7))
placements = []
records = bytearray()
x = y = row_height = 0
for char, (mask, ascent) in sorted(glyphs.items()):
    w, h = mask.size
    slot_w, slot_h = w + 2, h + 2
    if x + slot_w * 2 > width:
        x, y, row_height = 0, y + row_height, 0
    padded = Image.new("L", (slot_w, slot_h))
    padded.paste(mask, (1, 1))
    border = ImageChops.subtract(padded.filter(ImageFilter.MaxFilter(3)), padded)
    placements.extend([(x, y, padded), (x + slot_w, y, border)])
    records.extend(struct.pack("<IHHBBb", ord(char), x, y, w, h, ascent))
    x += 2 * slot_w
    row_height = max(slot_h, row_height)
height = (y + row_height + 15) // 16 * 16
sheet = Image.new("RGBA", (width, height), (255, 255, 255, 0))
for x, y, mask in placements:
    sprite = Image.new("RGBA", mask.size, "white")
    sprite.putalpha(mask)
    sheet.paste(sprite, (x, y))
sheet.save(out / "signs.png", optimize=True)
(out / "sign-glyphs.bin.gz").write_bytes(gzip.compress(records, mtime=0))
print(f"{len(glyphs)} vanilla glyphs in {width}x{height} pixels")
