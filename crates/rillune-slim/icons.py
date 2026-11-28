"""Write the GPUI app's icon set (src/icons.rs) out as SVG files for the Slint edition.

GPUI builds each icon's SVG at run time from the ICONS table; Slint needs files it can
embed at compile time. Run this after changing src/icons.rs:

    python crates/rillune-slim/icons.py

It rewrites crates/rillune-slim/ui/icons/*.svg and crates/rillune-slim/ui/icons.slint.
"""
import pathlib
import re

root = pathlib.Path(__file__).resolve().parent.parent.parent
src = (root / "src" / "icons.rs").read_text(encoding="utf8")
body = src[src.index("const ICONS"):src.index("fn glyph")]
entry = re.compile(
    r'\(\s*(?://[^\n]*\n\s*)*"([a-z0-9-]+)",\s*Paint::(\w+),\s*"([\d.]+)",\s*'
    r'(?://[^\n]*\n\s*)*r(#+)"(.*?)"\4,\s*\)',
    re.S,
)
out = root / "crates" / "rillune-slim" / "ui" / "icons"
out.mkdir(parents=True, exist_ok=True)
names = []
for name, paint, width, _, markup in entry.findall(body):
    fill, stroke = {
        "Line": ("none", "#ffffff"),
        "Solid": ("#ffffff", "none"),
        "Filled": ("#ffffff", "#ffffff"),
    }[paint]
    weight = "0" if paint == "Solid" else width
    (out / f"{name}.svg").write_text(
        "<svg xmlns='http://www.w3.org/2000/svg' width='24' height='24' viewBox='0 0 24 24' "
        f"fill='{fill}' stroke='{stroke}' stroke-width='{weight}' "
        f"stroke-linecap='round' stroke-linejoin='round'>{markup}</svg>",
        encoding="utf8",
    )
    names.append(name)
lines = [
    "// The app's own icon set (src/icons.rs), written out as SVG files by",
    "// crates/rillune-slim/icons.py. Each one is tinted with `colorize` where it is drawn.",
    "",
    "export global Icons {",
]
lines += [f'    out property <image> {n}: @image-url("icons/{n}.svg");' for n in sorted(names)]
lines += ["}", ""]
(out.parent / "icons.slint").write_text("\n".join(lines), encoding="utf8")
print(f"{len(names)} icons")
