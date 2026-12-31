"""Generates the logo files in assets/ from one shape, with no third-party packages.

The mark is a z whose diagonal is cut and crossed, so it reads as z and x at once.
Colors come from the Ash palette: https://github.com/zelkru/ash/blob/main/palette.md
"""
import struct
import zlib
from pathlib import Path

ASSETS = Path(__file__).resolve().parent.parent / "assets"
BG = (0x00, 0x00, 0x00)  # main background
FG = (0xF8, 0xF8, 0xF8)  # bright foreground
SIZES = [16, 20, 24, 32, 40, 48, 64, 128, 256]
SS = 8  # supersampling factor for smooth edges

# Polygons on a 32-unit grid. Even units keep the straight edges sharp at 16 px.
RADIUS = 7
SHAPES = [
    [(8, 8), (24, 8), (24, 12), (12, 24), (24, 24), (24, 24), (8, 24), (8, 20), (16, 12), (8, 12)],
    [(18, 20), (20, 18), (24, 22), (24, 24), (22, 24)],
]


def svg():
    paths = "".join(
        f'<path d="M{" ".join(f"{x} {y}" for x, y in shape)}z"/>' for shape in SHAPES
    )
    return (
        '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32">'
        f'<rect width="32" height="32" rx="{RADIUS}" fill="#000"/><g fill="#f8f8f8">{paths}</g></svg>\n'
    )


def inside(shape, x, y):
    hit = False
    for (x1, y1), (x2, y2) in zip(shape, shape[1:] + shape[:1]):
        if (y1 > y) != (y2 > y) and x < (x2 - x1) * (y - y1) / (y2 - y1) + x1:
            hit = not hit
    return hit


def color_at(x, y):
    """Returns the color of a point on the grid, or None outside the tile."""
    cx, cy = min(max(x, RADIUS), 32 - RADIUS), min(max(y, RADIUS), 32 - RADIUS)
    if (x - cx) ** 2 + (y - cy) ** 2 > RADIUS**2:
        return None
    return FG if any(inside(shape, x, y) for shape in SHAPES) else BG


def png(size):
    step = 32 / (size * SS)
    raw = bytearray()
    for j in range(size):
        raw.append(0)  # PNG filter type 0
        for i in range(size):
            points = [
                color_at((i * SS + si + 0.5) * step, (j * SS + sj + 0.5) * step)
                for sj in range(SS)
                for si in range(SS)
            ]
            hits = [c for c in points if c is not None]
            raw += bytes(round(sum(c[k] for c in hits) / len(hits)) if hits else 0 for k in range(3))
            raw.append(round(255 * len(hits) / SS**2))

    def chunk(kind, data):
        body = kind + data
        return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body))

    header = struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header) + chunk(b"IDAT", zlib.compress(bytes(raw), 9)) + chunk(b"IEND", b"")


def ico(images):
    out = bytearray(struct.pack("<HHH", 0, 1, len(images)))
    offset = 6 + 16 * len(images)
    for size, data in images.items():
        dim = 0 if size >= 256 else size
        out += struct.pack("<BBBBHHII", dim, dim, 0, 0, 1, 32, len(data), offset)
        offset += len(data)
    return bytes(out) + b"".join(images.values())


def main():
    files = {"logo.svg": svg().encode(), "zx.ico": ico({size: png(size) for size in SIZES})}
    for name, data in files.items():
        (ASSETS / name).write_bytes(data)
        print(f"wrote assets/{name} ({len(data)} bytes)")


main()
