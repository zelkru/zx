"""Draws public/moon.webp, the small dithered scene that sits on the bar. Needs ffmpeg.

One pixel here is two on the page.
"""

import math
import pathlib
import struct
import subprocess
import zlib

PUBLIC = pathlib.Path(__file__).parent.parent / "public"
BAYER = [[0]]
for _ in range(3):
    BAYER = [[4 * v for v in row] + [4 * v + 2 for v in row] for row in BAYER] + [
        [4 * v + 3 for v in row] + [4 * v + 1 for v in row] for row in BAYER
    ]


def dither(x, y, light):
    return light > (BAYER[y % 8][x % 8] + 0.5) / 64


def save(name, width, height, pixel):
    rows = b"".join(b"\0" + b"".join(bytes(pixel(x, y)) for x in range(width)) for y in range(height))

    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

    png = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0))
    png += chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b"")
    command = ["ffmpeg", "-v", "error", "-y", "-i", "-", "-c:v", "libwebp", "-lossless", "1", "-compression_level", "6"]
    subprocess.run([*command, PUBLIC / name], input=png, check=True)


def smooth(low, high, value):
    t = min(max((value - low) / (high - low), 0), 1)
    return t * t * (3 - 2 * t)


WIDTH, HEIGHT = 270, 84
MOON_X, MOON_Y, MOON_RADIUS = 196, 36, 33
# The dark plains of the moon: center, radius and depth.
SEAS = [(-0.4, -0.2, 0.5, 0.34), (-0.05, -0.38, 0.42, 0.3), (0.35, -0.12, 0.4, 0.3), (-0.3, 0.3, 0.45, 0.2)]
# Each ridge: peaks as (center, height, half width), brightness, depth of the mist, color.
RIDGES = [
    ([(112, 30, 62), (150, 18, 40), (232, 20, 44)], 0.55, 26, (92, 104, 110)),
    ([(62, 15, 50), (178, 19, 46), (214, 11, 40)], 0.62, 18, (106, 159, 181)),
]


def moon(x, y):
    dx, dy = (x + 0.5 - MOON_X) / MOON_RADIUS, (y + 0.5 - MOON_Y) / MOON_RADIUS
    if math.hypot(dx, dy) > 1:
        return 0
    # Bright at the top and lost in the mist below.
    light = 1 - 0.8 * smooth(-0.5, 1.1, dy + 0.2 * dx)
    return light - sum(depth * (1 - smooth(0, 1, math.hypot(dx - sx, dy - sy) / size)) for sx, sy, size, depth in SEAS)


def crest(peaks, x):
    height = max(tall * (1 - abs(x - center) / wide) for center, tall, wide in peaks)
    return HEIGHT - height - 1.4 * math.sin(x * 0.45) - 0.9 * math.sin(x * 1.1 + 1)


def scene(x, y):
    # Both ends dissolve into the page.
    side = smooth(0, 70, x) * (1 - smooth(WIDTH - 50, WIDTH, x))
    for peaks, light, mist, color in reversed(RIDGES):
        below = y - crest(peaks, x)
        if below >= 0:
            return (*color, 255) if dither(x, y, side * light * (1 - smooth(0, mist, below))) else (0, 0, 0, 255)
    return (216, 216, 216, 255) if dither(x, y, moon(x, y)) else (0, 0, 0, 0)


save("moon.webp", WIDTH, HEIGHT, scene)
