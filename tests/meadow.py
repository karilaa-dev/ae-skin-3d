"""Generate a repeatable Litematica workload with a clear patch at the origin."""
import gzip
from struct import pack


def text(value):
    data = value.encode()
    return pack(">H", len(data)) + data


def tag(kind, key, data):
    return bytes([kind]) + text(key) + data


def number(key, value):
    return tag(3, key, pack(">i", value))


def compound(key, *fields):
    return tag(10, key, b"".join(fields) + b"\0")


def vector(key, x, y, z):
    return compound(key, number("x", x), number("y", y), number("z", z))


def meadow(path, size):
    """Return the non-air count. Eight palette entries exercise split three-bit indices."""
    names = ("air", "grass_block", "dirt", "short_grass", "dandelion", "oak_log", "oak_leaves", "poppy")
    entries = b"".join(tag(8, "Name", text("minecraft:" + name)) + b"\0" for name in names)
    palette = tag(9, "BlockStatePalette", pack(">Bi", 10, len(names)) + entries)
    middle = size // 2
    height = 10
    blocks = bytearray(height * size * size)

    def place(x, y, z, block):
        if 0 <= x < size and 0 <= y < height and 0 <= z < size:
            blocks[(y * size + z) * size + x] = block

    for z in range(size):
        for x in range(size):
            seed = ((x * 56774319) ^ (z * 1277319391)) % 492113
            outer = (x - middle) ** 2 + (z - middle) ** 2 > 70
            h = 2 + (x // 9 + z // 11) % 3 if outer else 2
            for y in range(h):
                place(x, y, z, 1 if y == h - 1 else 2)
            if outer and seed % 4 == 0:
                place(x, h, z, 3 if seed % 5 else (7 if seed % 2 else 4))
            if outer and x % 13 == 6 and z % 16 == 10:
                for dy in range(2, 6):
                    radius = 1 if dy >= 4 else 2
                    for dx in range(-radius, radius + 1):
                        for dz in range(-radius, radius + 1):
                            if dy != 5 or abs(dx) + abs(dz) <= 1:
                                place(x + dx, h + dy, z + dz, 6)
                for y in range(4):
                    place(x, h + y, z, 5)

    words = [0] * ((len(blocks) * 3 + 63) // 64)
    for index, value in enumerate(blocks):
        word, bit = divmod(index * 3, 64)
        words[word] |= (value << bit) & ((1 << 64) - 1)
        if bit > 61:
            words[word + 1] |= value >> (64 - bit)
    states = tag(12, "BlockStates", pack(">i", len(words)) + pack(f">{len(words)}Q", *words))
    region = compound("Meadow", vector("Position", -middle, -2, -middle),
                      vector("Size", size, height, size), palette, states)
    path.write_bytes(gzip.compress(compound("", number("Version", 6), compound("Regions", region)), mtime=0))
    return len(blocks) - blocks.count(0)
