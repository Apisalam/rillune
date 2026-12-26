#!/usr/bin/env python3
"""Draw Rillune's own mark and write every icon the installers need.

The mark is Rillune's own and is its name: a lune (a moon, bitten to a crescent) and a
rill (the stream that cuts off its foot), in one solid shape that holds at 16 pixels.
Inside the program it wears the listener's accent; these are the violet ones.

Everything downstream is generated from here so the pictures cannot drift from each
other: assets/rillune.svg for Linux and the web, assets/hicolor/<size>/apps/rillune.png
for the icon theme, assets/rillune.ico for the Windows executable and installer, and
assets/mac/rillune.png, from which the Mac's package makes its icon.
"""

import os
import struct
import zlib

from PIL import Image, ImageDraw

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
ASSETS = os.path.join(ROOT, "assets")

ACCENT = (0x52, 0x47, 0xD1)  # theme::DEFAULT_ACCENT
ON_ACCENT = (0xFF, 0xFF, 0xFF)  # the dark theme's on_accent
CORNER = 0.25  # the same ratio as the 32 pixel brand tile with an 8 pixel corner
SIZES = [16, 24, 32, 48, 64, 128, 256]
MASTER = 1024


def shade(color, factor):
    return tuple(min(255, max(0, round(channel * factor))) for channel in color)


def tile(size, top, bottom):
    """The accent tile with light falling from the upper left, drawn at full size.

    A vertical ramp read as a sticker. Rotating the same ramp by forty five degrees puts
    the light where a viewer expects it and gives the badge a little depth at no cost.
    """
    diagonal = round(size * 1.42)
    ramp = Image.new("RGBA", (diagonal, diagonal), (0, 0, 0, 0))
    draw = ImageDraw.Draw(ramp)
    bands = 96
    for step in range(bands):
        fraction = step / (bands - 1)
        color = tuple(
            round(top[channel] + (bottom[channel] - top[channel]) * fraction)
            for channel in range(3)
        )
        draw.rectangle(
            (0, round(diagonal * step / bands), diagonal, round(diagonal * (step + 1) / bands)),
            fill=color + (255,),
        )
    ramp = ramp.rotate(45, resample=Image.BICUBIC)
    left = (ramp.width - size) // 2
    image = ramp.crop((left, (ramp.height - size) // 2, left + size, (ramp.height - size) // 2 + size))
    mask = Image.new("L", (size, size), 0)
    ImageDraw.Draw(mask).rounded_rectangle(
        (0, 0, size - 1, size - 1), radius=round(size * CORNER), fill=255
    )
    image.putalpha(mask)
    return image


TILE_TOP = (0x7F, 0x5A, 0xE9)  # theme::brand of the violet accent
TILE_BOTTOM = (0x32, 0x12, 0x87)
# On the 24 by 24 grid of the icons: the moon, the bite, and the stream's curve.
MOON = (12, 12, 10.2)
BITE = (17, 7.6, 7.7)
STREAM = [
    ((-2, 17.2), (2, 13.6), (4.8, 13.9), (8.2, 16.2)),
    ((8.2, 16.2), (11.6, 18.5), (14.4, 18.9), (18, 16.3)),
    ((18, 16.3), (21.6, 13.7), (22.5, 13.6), (26, 15.4)),
]
STREAM_PATH = "M-2 17.2C2 13.6 4.8 13.9 8.2 16.2S14.4 18.9 18 16.3 22.5 13.6 26 15.4"
STREAM_WIDTH = 2.0
SHARE = 0.68  # how much of the tile the mark takes


def mark(size, share=SHARE, color=ON_ACCENT):
    """The mark on a transparent square, taking `share` of it."""
    unit = size * share / 24
    at = size * (1 - share) / 2
    mask = Image.new("L", (size, size), 0)
    d = ImageDraw.Draw(mask)
    for (cx, cy, r), fill in ((MOON, 255), (BITE, 0)):
        d.ellipse([at + (cx - r) * unit, at + (cy - r) * unit, at + (cx + r) * unit, at + (cy + r) * unit], fill=fill)
    w = STREAM_WIDTH * unit / 2
    for a, b, c, e in STREAM:
        for step in range(601):
            t = step / 600
            x, y = (
                (1 - t) ** 3 * a[k] + 3 * (1 - t) ** 2 * t * b[k] + 3 * (1 - t) * t * t * c[k] + t**3 * e[k]
                for k in (0, 1)
            )
            x, y = at + x * unit, at + y * unit
            d.ellipse([x - w, y - w, x + w, y + w], fill=0)
    layer = Image.new("RGBA", (size, size), color + (0,))
    layer.putalpha(mask)
    return layer


def render(size):
    master = tile(MASTER, TILE_TOP, TILE_BOTTOM)
    # Small sizes get a larger mark: there the tile's air is worth less than the shape.
    master.alpha_composite(mark(MASTER, 0.8 if size <= 24 else SHARE))
    if size == MASTER:
        return master
    return master.resize((size, size), Image.LANCZOS)


def png_bytes(image):
    import io

    buffer = io.BytesIO()
    image.save(buffer, "PNG", optimize=True)
    return buffer.getvalue()


def write_ico(images, path):
    """An .ico of PNG payloads, which Vista and later read and older shells scale."""
    ordered = {size: image for size, image in images.items()}
    # The directory is written before the pictures, so the first picture starts
    # after all of the entries — a mistake here and Windows reads garbage.
    start = 6 + 16 * len(ordered)
    entries, body = [], b""
    for size in sorted(ordered):
        payload = png_bytes(ordered[size])
        width = 0 if size >= 256 else size
        height = 0 if size >= 256 else size
        entries.append(
            struct.pack(
                "<BBBBHHII",
                width,
                height,
                0,
                0,
                1,
                32,
                len(payload),
                start + len(body),
            )
        )
        body += payload
    with open(path, "wb") as handle:
        handle.write(struct.pack("<HHH", 0, 1, len(entries)))
        for entry in entries:
            handle.write(entry)
        handle.write(body)


def write_svg(path):
    """The same picture in vector form."""
    size = 512
    hexes = lambda color: "#%02x%02x%02x" % color
    at = size * (1 - SHARE) / 2
    k = size * SHARE / 24
    open(path, "w").write(
        f"""<svg xmlns="http://www.w3.org/2000/svg" width="512" height="512" viewBox="0 0 512 512">
  <title>Rillune</title>
  <defs>
    <linearGradient id="tile" x1="0" y1="0" x2="1" y2="1">
      <stop offset="0" stop-color="{hexes(TILE_TOP)}"/>
      <stop offset="1" stop-color="{hexes(TILE_BOTTOM)}"/>
    </linearGradient>
    <mask id="rill">
      <rect width="24" height="24" fill="#000"/>
      <circle cx="{MOON[0]}" cy="{MOON[1]}" r="{MOON[2]}" fill="#fff"/>
      <circle cx="{BITE[0]}" cy="{BITE[1]}" r="{BITE[2]}" fill="#000"/>
      <path d="{STREAM_PATH}" fill="none" stroke="#000" stroke-width="{STREAM_WIDTH}"/>
    </mask>
  </defs>
  <rect width="512" height="512" rx="{size * CORNER:.0f}" fill="url(#tile)"/>
  <g transform="translate({at:.1f} {at:.1f}) scale({k:.4f})">
    <rect width="24" height="24" fill="{hexes(ON_ACCENT)}" mask="url(#rill)"/>
  </g>
</svg>
"""
    )


def write_phone():
    """The phone's launcher icon: the tile and the mark on their own layers, and whole
    ones for systems that know no layers."""
    res = os.path.join(ROOT, "mobile", "android", "app", "src", "main", "res")
    # Without the rounded corners: the launcher cuts its own shape.
    big = tile(MASTER * 2, TILE_TOP, TILE_BOTTOM)
    inset = MASTER // 2
    big.crop((inset, inset, inset + MASTER, inset + MASTER)).resize((432, 432), Image.LANCZOS).save(
        os.path.join(res, "drawable-nodpi", "icon_tile.png"), optimize=True
    )
    mark(MASTER, 0.45).resize((432, 432), Image.LANCZOS).save(
        os.path.join(res, "drawable-nodpi", "icon_moon.png"), optimize=True
    )
    for name, size in (("mdpi", 48), ("hdpi", 72), ("xhdpi", 96), ("xxhdpi", 144), ("xxxhdpi", 192)):
        render(size).save(os.path.join(res, f"mipmap-{name}", "ic_launcher.png"), optimize=True)


def write_mac():
    """What a Mac's Dock, Finder and previews show on a sharp screen: up to 1024 pixels."""
    folder = os.path.join(ASSETS, "mac")
    os.makedirs(folder, exist_ok=True)
    # Drawn twice as large first, so that its edges are smooth.
    big = tile(MASTER * 2, TILE_TOP, TILE_BOTTOM)
    big.alpha_composite(mark(MASTER * 2))
    big.resize((MASTER, MASTER), Image.LANCZOS).save(os.path.join(folder, "rillune.png"), optimize=True)


def main():
    images = {size: render(size) for size in SIZES}
    write_svg(os.path.join(ASSETS, "rillune.svg"))
    for size, image in images.items():
        folder = os.path.join(ASSETS, "hicolor", f"{size}x{size}", "apps")
        os.makedirs(folder, exist_ok=True)
        image.save(os.path.join(folder, "rillune.png"), optimize=True)
    scalable = os.path.join(ASSETS, "hicolor", "scalable", "apps")
    os.makedirs(scalable, exist_ok=True)
    write_svg(os.path.join(scalable, "rillune.svg"))
    write_ico(images, os.path.join(ASSETS, "rillune.ico"))
    write_phone()
    write_mac()
    print("sizes:", ", ".join(str(size) for size in SIZES))


if __name__ == "__main__":
    main()
