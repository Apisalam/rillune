#!/usr/bin/env python3
"""Draw Rillune's own mark and write every icon the installers need.

The mark is Rillune's own and is its name: a rill (a small stream) under a lune (a
crescent moon), the crescent cut from a record with its grooves, on a violet tile lit
from the upper left. Small sizes drop the grooves, then the stream.

Everything downstream is generated from here so the pictures cannot drift from each
other: assets/rillune.svg for Linux and the web, assets/hicolor/<size>/apps/rillune.png
for the icon theme, and assets/rillune.ico for the Windows executable and installer.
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
    ramp = ramp.rotate(-45, resample=Image.BICUBIC)
    left = (ramp.width - size) // 2
    image = ramp.crop((left, (ramp.height - size) // 2, left + size, (ramp.height - size) // 2 + size))
    mask = Image.new("L", (size, size), 0)
    ImageDraw.Draw(mask).rounded_rectangle(
        (0, 0, size - 1, size - 1), radius=round(size * CORNER), fill=255
    )
    image.putalpha(mask)
    return image


TILE_TOP = (0x7B, 0x6C, 0xFF)  # a bright violet where the light falls
TILE_BOTTOM = (0x24, 0x18, 0x6E)  # a deep indigo in the far corner
MOON = (0.47, 0.41, 0.29)  # the record: centre x, centre y, radius
BITE = (0.60, 0.30, 0.245)  # the circle that cuts the crescent out of it


def crescent_mask(size, scale=1.0):
    """The crescent: the record with a circle taken out of its upper right."""
    mask = Image.new("L", (size, size), 0)
    d = ImageDraw.Draw(mask)
    cx, cy, r = (v * size for v in MOON)
    d.ellipse([cx - r, cy - r, cx + r, cy + r], fill=255)
    bx, by, br = (v * size for v in BITE)
    d.ellipse([bx - br, by - br, bx + br, by + br], fill=0)
    return mask


def glyph_layer(size, target):
    """Rillune's mark, inked on a transparent layer the size of the tile.

    The name is the picture: a rill, a small stream, under a lune, a crescent moon
    cut from a record with its grooves still on it. At small sizes the grooves and
    then the stream are left out, so what remains is still clearly a crescent.
    """
    layer = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    moon = crescent_mask(size)
    white = Image.new("RGBA", (size, size), ON_ACCENT + (255,))
    layer.paste(white, (0, 0), moon)
    cx, cy, r = (v * size for v in MOON)
    if target > 32:
        # Grooves: thin rings of the tile colour, kept inside the crescent.
        grooves = Image.new("L", (size, size), 0)
        gd = ImageDraw.Draw(grooves)
        for k, width in ((0.78, 0.010), (0.58, 0.009)):
            rr = r * k
            gd.ellipse([cx - rr, cy - rr, cx + rr, cy + rr], outline=255, width=max(1, round(width * size)))
        grooves = Image.composite(grooves, Image.new("L", (size, size), 0), moon)
        tint = Image.new("RGBA", (size, size), shade(TILE_BOTTOM, 1.6) + (150,))
        layer.paste(tint, (0, 0), grooves)
    if target > 24:
        # The rill: one smooth wave under the moon.
        import math

        # Drawn into one mask at full strength and laid on once, so the segments of
        # the curve cannot double up where they meet.
        stream = Image.new("L", (size, size), 0)
        wave = ImageDraw.Draw(stream)
        y0 = 0.835 * size
        amp = 0.032 * size
        width = round((0.048 if target > 48 else 0.07) * size)
        # Round dots stamped close together along the curve: a thick line drawn in
        # segments leaves notches where the segments meet.
        for step in range(1601):
            t = step / 1600
            x = (0.22 + 0.56 * t) * size
            y = y0 + amp * math.sin(t * 2 * math.pi * 1.5)
            wave.ellipse([x - width / 2, y - width / 2, x + width / 2, y + width / 2], fill=255)
        layer.paste(Image.new("RGBA", (size, size), ON_ACCENT + (255,)), (0, 0), stream)
    return layer


def render(size):
    master = tile(MASTER, TILE_TOP, TILE_BOTTOM)
    master.alpha_composite(glyph_layer(MASTER, size))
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
    """The same picture in vector form: the crescent as a masked record, the grooves
    clipped to it, and the wave as one path."""
    import math

    size = 512
    hexes = lambda color: "#%02x%02x%02x" % color
    cx, cy, r = (v * size for v in MOON)
    bx, by, br = (v * size for v in BITE)
    points = []
    for step in range(61):
        t = step / 60
        x = (0.22 + 0.56 * t) * size
        y = 0.835 * size + 0.032 * size * math.sin(t * 2 * math.pi * 1.5)
        points.append(f"{x:.1f} {y:.1f}")
    rings = "".join(
        f'<circle cx="{cx:.1f}" cy="{cy:.1f}" r="{r * k:.1f}" stroke-width="{w * size:.1f}"/>'
        for k, w in ((0.78, 0.010), (0.58, 0.009))
    )
    open(path, "w").write(
        f"""<svg xmlns="http://www.w3.org/2000/svg" width="512" height="512" viewBox="0 0 512 512">
  <title>Rillune</title>
  <defs>
    <linearGradient id="tile" x1="0" y1="0" x2="1" y2="1">
      <stop offset="0" stop-color="{hexes(TILE_TOP)}"/>
      <stop offset="1" stop-color="{hexes(TILE_BOTTOM)}"/>
    </linearGradient>
    <mask id="crescent">
      <circle cx="{cx:.1f}" cy="{cy:.1f}" r="{r:.1f}" fill="#fff"/>
      <circle cx="{bx:.1f}" cy="{by:.1f}" r="{br:.1f}" fill="#000"/>
    </mask>
  </defs>
  <rect width="512" height="512" rx="{size * CORNER:.0f}" fill="url(#tile)"/>
  <g mask="url(#crescent)">
    <circle cx="{cx:.1f}" cy="{cy:.1f}" r="{r:.1f}" fill="{hexes(ON_ACCENT)}"/>
    <g fill="none" stroke="{hexes(shade(TILE_BOTTOM, 1.6))}" stroke-opacity="0.6">{rings}</g>
  </g>
  <polyline points="{' '.join(points)}" fill="none" stroke="{hexes(ON_ACCENT)}" stroke-width="{0.048 * size:.1f}" stroke-linecap="round" stroke-linejoin="round"/>
</svg>
"""
    )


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
    print("sizes:", ", ".join(str(size) for size in SIZES))


if __name__ == "__main__":
    main()
