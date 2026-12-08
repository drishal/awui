#!/usr/bin/env python3
"""Generates crates/awui-rune/src/icons.rs from src/web/icons.tsx, so the native client draws awui's own
16px icons 1:1 and never a hand-copied approximation. Run it after icons.tsx changes."""
import re, sys

src = open('src/web/icons.tsx').read()
chunks = re.split(r'\nexport (?:const|function) ', src)[1:]

def f(x):
    s = ('%.4f' % x).rstrip('0').rstrip('.')
    return s if s else '0'

def circle(cx, cy, r):
    return f"M{f(cx - r)} {f(cy)}a{f(r)} {f(r)} 0 1 0 {f(2 * r)} 0a{f(r)} {f(r)} 0 1 0 {f(-2 * r)} 0"

def rect(x, y, w, h, rx):
    rx = min(rx, w / 2, h / 2)
    if rx == 0:
        return f"M{f(x)} {f(y)}h{f(w)}v{f(h)}h{f(-w)}z"
    return (f"M{f(x + rx)} {f(y)}h{f(w - 2 * rx)}a{f(rx)} {f(rx)} 0 0 1 {f(rx)} {f(rx)}v{f(h - 2 * rx)}"
            f"a{f(rx)} {f(rx)} 0 0 1 {f(-rx)} {f(rx)}h{f(-(w - 2 * rx))}a{f(rx)} {f(rx)} 0 0 1 {f(-rx)} {f(-rx)}"
            f"v{f(-(h - 2 * rx))}a{f(rx)} {f(rx)} 0 0 1 {f(rx)} {f(-rx)}z")

def attr(tag, name, default=None):
    m = re.search(r'\b' + name + r'="([^"]*)"', tag)
    return m.group(1) if m else default

out = []
for c in chunks:
    name = re.match(r'(\w+)', c).group(1)
    if not (name.startswith('Icon') or name == 'RaySpinner'):
        continue
    body = c.split('<Svg')[1] if '<Svg' in c else c.split('<svg')[1]
    stroke, fill = [], []
    for tag in re.findall(r'<(?:path|circle|rect)\b[^>]*?/>', body):
        kind = tag[1:].split()[0]
        if kind == 'path':
            d = attr(tag, 'd')
            shape = d
        elif kind == 'circle':
            shape = circle(float(attr(tag, 'cx')), float(attr(tag, 'cy')), float(attr(tag, 'r')))
        else:
            shape = rect(float(attr(tag, 'x')), float(attr(tag, 'y')), float(attr(tag, 'width')), float(attr(tag, 'height')), float(attr(tag, 'rx', '0')))
        filled = attr(tag, 'fill') == 'currentColor'
        stroked = attr(tag, 'stroke') != 'none'
        if attr(tag, 'strokeOpacity'):  # the spinner's track: not a glyph
            continue
        if filled:
            fill.append(shape)
        if stroked and attr(tag, 'fill') != 'none' or (stroked and not filled):
            stroke.append(shape)
    ident = 'RAYS' if name == 'RaySpinner' else re.sub(r'(?<!^)(?=[A-Z])', '_', name[4:]).upper()
    out.append((ident, name, ''.join(stroke), ''.join(fill)))

lines = [
    "//! awui's own 16px icons, generated from `src/web/icons.tsx` by `scripts/gen-rune-icons.py`: one grid, a 1.5 stroke,",
    "//! round caps. Do not edit by hand; the web's file is the source and this one is its 1:1 native copy. A circle or",
    "//! rect in the TSX becomes a path here, and an element the TSX fills (the dots of \"more\" and \"grip\") is in `fill`.",
    "",
    "/// One icon: the strokes, and the parts that are filled with the same colour.",
    "#[derive(Clone, Copy, Debug)]",
    "pub struct Glyph {",
    "    pub stroke: &'static str,",
    "    pub fill: &'static str,",
    "}",
    "",
]
for ident, name, st, fl in out:
    lines.append(f"/// `{name}`.")
    lines.append(f'pub const {ident}: Glyph = Glyph {{ stroke: "{st}", fill: "{fl}" }};')
open('crates/awui-rune/src/icons.rs', 'w').write('\n'.join(lines) + '\n')
print(len(out), 'icons')
