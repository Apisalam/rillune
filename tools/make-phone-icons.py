"""Writes mobile/lib/glyphs.dart from the window's own icons, so that both draw the same.

    python tools/make-phone-icons.py
"""
import pathlib
import re

ROOT = pathlib.Path(__file__).resolve().parent.parent
ICONS = ROOT / 'crates/rillune-slim/ui/icons'
NAMES = '''add arrow-back artist albums audio back bluetooth check chevron-down chevron-up clock close computer delete devices
download downloaded equalizer files filter forward grid headphones history home image import info like liked link lock maximize
more moon new-playlist note palette pin play-solid playlists queue rename repeat reset search server settings shuffle
smart-shuffle sort speaker speed stats sun sync thumbs-down timer toast-error translate trash tv volume volume-low volume-off
words library cloud play-circle decks'''.split()
# What only a phone needs, or draws a little otherwise.
OWN = {
    'drag': '<path d="M5 9h14M5 15h14"/>',
    'radio': '<circle cx="12" cy="12" r="2"/><path d="M8 16a5.7 5.7 0 0 1 0-8M16 8a5.7 5.7 0 0 1 0 8M5.2 18.8a9.6 9.6 0 0 1 0-13.6M18.8 5.2a9.6 9.6 0 0 1 0 13.6"/>',
    'offline': '<path d="M4 9a12 12 0 0 1 16 0M7 12.500a8 8 0 0 1 10 0M10 16a4 4 0 0 1 4 0M12 19.500v.01M3 3l18 18"/>',
    'alert': '<circle cx="12" cy="12" r="9"/><path d="M12 7.500v5.500M12 16.500v.01"/>',
    'phone': '<rect x="7" y="3" width="10" height="18" rx="2.500"/><path d="M11 18h2"/>',
    'undo': '<path d="M8 5 4 9l4 4"/><path d="M4 9h10a5.500 5.500 0 0 1 0 11H9"/>',
    'disk': '<path d="M4.5 6.500C4.500 4.800 7.900 3.500 12 3.500s7.500 1.300 7.500 3-3.400 3-7.500 3-7.500-1.300-7.500-3z"/><path d="M4.500 6.500v11c0 1.700 3.400 3 7.500 3s7.500-1.300 7.500-3v-11M4.500 12c0 1.700 3.400 3 7.500 3s7.500-1.300 7.500-3"/>',
    'globe': '<circle cx="12" cy="12" r="9"/><path d="M3 12h18M12 3c3 3 3 15 0 18M12 3c-3 3-3 15 0 18"/>',
    'lyrics': '<path d="M5 5h14a1.500 1.500 0 0 1 1.500 1.500v9A1.500 1.500 0 0 1 19 17h-7l-4.500 3.500V17H5a1.500 1.500 0 0 1-1.500-1.500v-9A1.500 1.500 0 0 1 5 5z"/><path d="M7.500 9.500h9M7.500 12.800h5.500"/>',
    'spark': '<path d="M12 3l1.800 5.200L19 10l-5.200 1.800L12 17l-1.800-5.200L5 10l5.200-1.800z"/><path d="M19 16l.8 2.200L22 19l-2.200.8L19 22l-.8-2.200L16 19l2.200-.8z"/>',
    'minus': '<path d="M5 12h14"/>',
    'previous': '<path d="M6 5.500v13"/><path d="M18.500 6.200v11.600L9.500 12z" fill="currentColor"/>',
    'next': '<path d="M18 5.500v13"/><path d="M5.500 6.200v11.600L14.500 12z" fill="currentColor"/>',
    'pause': '<path d="M8.300 5.500v13M15.700 5.500v13" stroke-width="3.800"/>',
    'share': '<path d="M12 15V4M8 7.500 12 3.500l4 4M5 12v7a1 1 0 0 0 1 1h12a1 1 0 0 0 1-1v-7"/>',
    # TIDAL's mark, filled, as its design guidelines draw it.
    'tidal': '<path d="M1.75 9l3.5-3.5 3.5 3.5-3.5 3.5zM8.25 9l3.5-3.5 3.5 3.5-3.5 3.5zM14.75 9l3.5-3.5 3.5 3.5-3.5 3.5zM8.25 15.5l3.5-3.5 3.5 3.5-3.5 3.5z" fill="currentColor" stroke="none"/>',
    'repeat-one': '<path d="m17 3 3 3-3 3"/><path d="M4 11V9a3 3 0 0 1 3-3h13M7 21l-3-3 3-3"/><path d="M20 13v2a3 3 0 0 1-3 3H4"/><path d="M11 10.500 12.500 9.500V15"/>',
}

def number(v, d=0.0):
    return float(re.sub('[a-z%]+$', '', v)) if v not in (None, '') else d

def attribute(tag, name):
    m = re.search(r'(?<![\w-])' + name + r'''=["']([^"']*)''', tag)
    return m[1] if m else None

def shapes(body, scale, offset, root_fill, root_stroke):
    out = []
    def fmt(x):
        return f'{x:.3f}'.rstrip('0').rstrip('.')
    for tag in re.findall(r'<(?:path|circle|ellipse|line|polyline|polygon|rect)\b[^>]*>', body):
        kind = re.match(r'<(\w+)', tag)[1]
        fill, stroke = attribute(tag, 'fill') or root_fill, attribute(tag, 'stroke') or root_stroke
        width = number(attribute(tag, 'stroke-width'), 0)
        a = lambda n, d=0.0: number(attribute(tag, n), d)
        if kind == 'path':
            d = attribute(tag, 'd')
        elif kind == 'circle':
            x, y, r = a('cx'), a('cy'), a('r')
            d = f'M{x - r} {y}a{r} {r} 0 1 0 {2 * r} 0a{r} {r} 0 1 0 {-2 * r} 0Z'
        elif kind == 'ellipse':
            x, y, r, s = a('cx'), a('cy'), a('rx'), a('ry')
            d = f'M{x - r} {y}a{r} {s} 0 1 0 {2 * r} 0a{r} {s} 0 1 0 {-2 * r} 0Z'
        elif kind == 'line':
            d = f"M{a('x1')} {a('y1')}L{a('x2')} {a('y2')}"
        elif kind == 'rect':
            x, y, w, h = a('x'), a('y'), a('width'), a('height')
            r = min(a('rx', a('ry')), w / 2, h / 2)
            d = f'M{x + r} {y}H{x + w - r}A{r} {r} 0 0 1 {x + w} {y + r}V{y + h - r}A{r} {r} 0 0 1 {x + w - r} {y + h}H{x + r}A{r} {r} 0 0 1 {x} {y + h - r}V{y + r}A{r} {r} 0 0 1 {x + r} {y}Z' if r else f'M{x} {y}h{w}v{h}h{-w}Z'
        else:
            p = attribute(tag, 'points').replace(',', ' ').split()
            d = 'M' + ' L'.join(f'{p[i]} {p[i + 1]}' for i in range(0, len(p), 2)) + ('Z' if kind == 'polygon' else '')
        filled, drawn = fill not in (None, 'none'), stroke not in (None, 'none')
        out.append((d, filled, drawn, width))
    return out

def main():
    rows = []
    for name in NAMES + list(OWN):
        if name in OWN:
            body, box, wide, fill, stroke = OWN[name], '0 0 24 24', 1.9, 'none', 'x'
        else:
            svg = (ICONS / f'{name}.svg').read_text(encoding='utf8')
            head, body = re.search(r'<svg([^>]*)>(.*)</svg>', svg, re.S).groups()
            box, wide = attribute(head, 'viewBox') or '0 0 24 24', number(attribute(head, 'stroke-width'), 2)
            fill, stroke = attribute(head, 'fill') or 'black', attribute(head, 'stroke') or 'none'
            g = re.search(r'<g\b([^>]*)>', body)
            if g:
                fill, stroke = attribute(g[1], 'fill') or fill, attribute(g[1], 'stroke') or stroke
                wide = number(attribute(g[1], 'stroke-width'), wide)
        size = number(box.split()[2])
        parts = ', '.join(f"(r'{d}', {str(f).lower()}, {str(s).lower()}, {w or wide})" for d, f, s, w in shapes(body, 1, 0, fill, stroke))
        rows.append(f"  '{name}': ({size}, [{parts}]),")
    (ROOT / 'mobile/lib/glyphs.dart').write_text('// Written by tools/make-phone-icons.py from the window\'s icons.\n\n/// Each icon: how wide it is drawn, and its lines: the path, whether it is filled,\n/// whether it is drawn, and how thick.\nconst glyphs = <String, (double, List<(String, bool, bool, double)>)>{\n' + '\n'.join(rows) + '\n};\n', encoding='utf8', newline='\n')
    print(len(rows), 'icons')

main()
