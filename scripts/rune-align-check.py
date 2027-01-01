#!/usr/bin/env python3
"""Fail on Rune content crowding the inner edge of a rounded or bordered card.

From the repository root, inside devenv shell:

    CARGO_TARGET_DIR=$HOME/.cache/awui-target-guard python3 scripts/rune-align-check.py

The default invokes the real application per registered scene with --tree.
Use --scene NAME (repeatable) for a subset and --binary PATH to avoid Cargo
rebuilding while iterating. No PNG is needed for this check.

--json prints machine-readable findings. --baseline FILE suppresses the findings
recorded in FILE; --update-baseline explicitly rewrites FILE with this run's
findings. Suppress deliberately non-card surfaces in the short allowlist below,
never in a baseline merely because an edge currently has an unknown reason.
"""

import argparse
import glob
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parent.parent
MAIN = ROOT / "crates/awui-rune/src/main.rs"
MANIFEST = ROOT / "crates/awui-rune/Cargo.toml"
MIN_GAP = 6.0

# Full-bleed regions and compact centered glyphs. Patterns match the whole
# element path. These are not excuses for prose or child-card layout.
ALLOWLIST = (
    (re.compile(r".*/(?:hairline|divider|rule|top-rule)(?:/.*)?$"), "A hairline spans a surface as a divider, not text or a child card."),
    (re.compile(r".*/switch-(?:thumb|fill)(?:/.*)?$"), "Switch paint is centred in the small switch control."),
    (re.compile(r".*/key-[^/]+(?:/.*)?$"), "A keyboard shortcut's 20px keycap centres its glyph."),
    (re.compile(r".*/(?:choice-\d+/#0)(?:/.*)?$"), "The 20px answer-number tile centres its glyph."),
    (re.compile(r".*/(?:choice-tag|.*-pill)(?:/.*)?$"), "A micro label is centred in its small label pill."),
    (re.compile(r".*/start-controls/start-[\w-]+(?:/.*)?$"), "A start-screen chip is a compact pill that centres its label vertically."),
    (re.compile(r".*/side-facts/side-quote/#0$"), "The 28px compact action centres its 20px label, as the web's .btn-small does."),
    (re.compile(r".*/setup-foot/setup-back/#0$"), "The 34px button centres its 21px label, as the web's .btn does."),
    (re.compile(r".*/(?:effort-labels)(?:/.*)?$"), "Effort stop labels centre beneath their interactive track."),
    (re.compile(r".*/(?:badge|pending-badge|rail-badge|mono|review-chip|island-pill|island-bubble)(?:/.*)?$"), "A small badge, monogram, or status chip centres its own glyph and label inside it."),
    (re.compile(r"(?:.*/perm-\d+|.*rooms-open/room-[\w-]+)$"), "A selected row's accent wash is deliberately full-bleed; its text has the row inset."),
    (re.compile(r".*/(?:more-rule)(?:/.*)?$"), "The menu's rule spans its full-width divider lane."),
    (re.compile(r".*/model-filters-(?:back|on)-end$"), "The fade behind an end's button meets the panel's border; the button on it has the inset."),
    (re.compile(r".*/(?:scrollbar|scroll-track|scroll-thumb)(?:/.*)?$"), "Scrollbars occupy their viewport's trailing gutter."),
    (re.compile(r".*/(?:image-fill|media-fill)(?:/.*)?$"), "Media fill intentionally spans its bounded container."),
    (re.compile(r".*/(?:review-body/review-diff|file-body/file-viewport/file-code)$"), "The code plane occupies the pane below its header, clipped by the pane's rounded border."),
    (re.compile(r".*/terminal-pane/term-focus/term-screen/term-grid/.*$"), "The terminal clips intentionally rows wider than its grid viewport; cell glyphs are not card prose."),
)


def box(rect):
    x, y, w, h = rect
    return float(x), float(y), float(x + w), float(y + h)


def visible(e):
    return not e.get("inert") and not e.get("exiting") and e.get("opacity", 1) > 0.01


def colored(e, field):
    value = e.get(field)
    return bool(isinstance(value, str) and re.fullmatch(r"#[0-9a-fA-F]{8}", value) and int(value[-2:], 16) >= 3)


def card(e):
    """A border or a rounded filled card, excluding small solid button faces.

    Kit Outline/Contrast labelled buttons do not advertise a borderColor and
    use Compact/Small `center()`, not content-card padding.
    """
    return colored(e, "borderColor") or (colored(e, "fill") and e.get("radius", 0) > 0 and e.get("role") != "button")


def content(e):
    if e.get("role") == "button":
        return None
    if e.get("role") == "separator":
        return "divider"
    if e.get("text"):
        return "text"
    if e.get("video") or e.get("image") or e.get("media"):
        return "divider"
    if colored(e, "fill") or colored(e, "borderColor"):
        return "paint"
    return None


def parent_indices(es):
    by_path = {e["path"]: i for i, e in enumerate(es)}
    out = []
    for e in es:
        parent = e.get("parent")
        if not isinstance(parent, int) or not 0 <= parent < len(es):
            path = e["path"].rsplit("/", 1)[0]
            parent = by_path.get(path)
        out.append(parent)
    return out


def lineage(i, parents):
    seen = set()
    while i is not None and i not in seen:
        yield i
        seen.add(i)
        i = parents[i]


def inside(inner, outer):
    ix0, iy0, ix1, iy1 = box(inner)
    ox0, oy0, ox1, oy1 = box(outer)
    w = max(0.0, min(ix1, ox1) - max(ix0, ox0))
    h = max(0.0, min(iy1, oy1) - max(iy0, oy0))
    return w > 0 and h > 0 and w * h >= (ix1 - ix0) * (iy1 - iy0) * 0.75


def descendants(i, es, parents):
    """Yield visible paint that geometrically belongs to this container.

    Fill-less wrappers carry content for the card, so their subtrees remain
    inspectable. A bounded nested child contributes its own edge to this
    container and then owns its prose independently.
    """
    for j, e in enumerate(es):
        if j == i or not visible(e):
            continue
        chain = list(lineage(j, parents))
        desc = i in chain[:-1]
        if not desc and not e.get("parent"):
            desc = e["path"].startswith(es[i]["path"].rstrip("/") + "/")
        if not desc or not inside(e["rect"], es[i]["rect"]):
            continue
        yield j, e, chain[:-1]



def sized_marker(e):
    """Concentric dot/ring or a bare vector icon, not a nested card's edge."""
    rect = e["rect"]
    return bool(rect[2] <= 18 and rect[3] <= 18 and (e.get("radius", 0) > 0 or e.get("fill") == "#00000000"))


def side_rect(e):
    x0, y0, x1, y1 = box(e["rect"])
    size = e.get("textSize")
    if e.get("text") and size:
        # A single measured line may reserve extra height within a centre_y
        # line box. Only genuinely unused vertical box height is centred out.
        if not e.get("textCut") and len(e["text"].splitlines()) == 1:
            slack = max(0.0, (y1 - y0) - size[1]) / 2
            y0 += slack
            y1 -= slack
    return x0, y0, x1, y1


def gaps(outer, inner, border):
    x0, y0, x1, y1 = box(outer)
    return ("left", inner[0] - x0 - border), ("top", inner[1] - y0 - border), ("right", x1 - inner[2] - border), ("bottom", y1 - inner[3] - border)


def check_tree(scene, raw):
    es = [e for e in raw.get("elements", []) if isinstance(e.get("path"), str) and isinstance(e.get("rect"), list) and len(e["rect"]) == 4 and all(isinstance(n, (float, int)) for n in e["rect"])]
    if not es:
        raise ValueError("Rune's tree has no usable elements[]")
    parents = parent_indices(es)
    cards = {i for i, e in enumerate(es) if card(e)}
    findings = []
    for i, owner in enumerate(es):
        if i not in cards:
            continue
        border = 1.0 if colored(owner, "borderColor") else 0.0
        for j, child, _ in descendants(i, es, parents):
            kind = content(child)
            if not kind or kind == "divider":
                continue
            ancestors = list(lineage(j, parents))
            nested = [k for k in ancestors[:-1] if k in cards]
            own = next((at for at, k in enumerate(ancestors[:-1]) if k == i), None)
            if own is not None:
                nested = nested[:nested.index(i)] if i in nested else []
            else:
                nested = [k for k in nested if es[k]["path"].startswith(es[i]["path"].rstrip("/") + "/")]
            if nested:
                # A further opaque nested box is a boundary of its own.
                continue
            path_between = []
            start = es[i]["path"].rstrip("/") + "/"
            if child["path"].startswith(start):
                current = child["path"].rsplit("/", 1)[0]
                root = es[i]["path"]
                while current != root:
                    path_between.append(by_path(es, current))
                    current = current.rsplit("/", 1)[0]
            indices = set(ancestors[:-1]) | set(path_between)
            indices.discard(i)
            if any(es[k].get("clips") or sized_marker(es[k]) for k in indices):
                continue
            if child["rect"][2] <= 4 or child["rect"][3] <= 4 and not child.get("text"):
                continue
            if any(pattern.fullmatch(child["path"]) for pattern, _ in ALLOWLIST):
                continue
            for side, gap in gaps(owner["rect"], side_rect(child), border):
                if gap < MIN_GAP - 0.02:
                    findings.append({"scene": scene, "path": child["path"], "side": side, "gap_px": round(gap, 2), "text": child.get("text", ""), "container": owner["path"]})
    return findings


def by_path(es, path):
    return next((i for i, e in enumerate(es) if e["path"] == path), -1)



def scenes():
    src = MAIN.read_text()
    a = src.index("scenes: &[")
    b = src.index("\n        ]", a)
    return re.findall(r'^\s{12}\("([^"]+)",', src[a:b], re.MULTILINE)


def keys(rows):
    return {(r["scene"], r["path"], r["side"], r["text"]) for r in rows}


def read_baseline(path):
    raw = json.loads(path.read_text())
    rows = raw.get("violations", raw) if isinstance(raw, (dict, list)) else None
    if not isinstance(rows, list):
        raise ValueError(f"{path}: expected a JSON list or violations[]")
    return keys(rows)


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--scene", action="append", dest="scenes")
    p.add_argument("--binary", type=Path)
    p.add_argument("--json", action="store_true")
    p.add_argument("--baseline", type=Path)
    p.add_argument("--update-baseline", action="store_true")
    p.add_argument("--tree-dir", type=Path)
    p.add_argument("--list-scenes", action="store_true")
    args = p.parse_args()
    names = scenes()
    if args.list_scenes:
        print("\n".join(args.scenes or names))
        return 0
    if set(args.scenes or []).difference(names):
        p.error("unknown scene: " + ", ".join(sorted(set(args.scenes).difference(names))))
    if args.update_baseline and not args.baseline:
        p.error("--update-baseline requires --baseline")
    try:
        baseline = read_baseline(args.baseline) if args.baseline and not args.update_baseline else set()
    except (OSError, ValueError) as error:
        print(f"rune-align: {error}", file=sys.stderr)
        return 2
    if args.binary:
        if not args.binary.is_file():
            p.error(f"binary not found: {args.binary}")
        cmd = [str(args.binary.resolve())]
    else:
        cargo = shutil.which("cargo")
        if not cargo:
            p.error("cargo not found; run in devenv shell or pass --binary")
        cmd = [cargo, "run", "--quiet", "--manifest-path", str(MANIFEST), "-p", "awui-rune", "--"]
    cmd += ["--no-stream", "--reduced-motion", "--size", "1280x860", "--scale", "1"]
    env = os.environ.copy()
    env.pop("WAYLAND_DISPLAY", None)
    env.pop("DISPLAY", None)
    if not env.get("VK_ICD_FILENAMES"):
        icds = sorted(glob.glob("/nix/store/*-mesa-*/share/vulkan/icd.d/lvp_icd*.json"), reverse=True)
        if icds:
            env["VK_ICD_FILENAMES"] = icds[0]
            libs = [str(Path(icds[0]).parents[3] / "lib")]
            for package in ("vulkan-loader", "libglvnd"):
                libs.extend(glob.glob(f"/nix/store/*-{package}-*/lib"))
            libs = list(dict.fromkeys(libs))
            env["LD_LIBRARY_PATH"] = ":".join(libs + [env["LD_LIBRARY_PATH"]] if env.get("LD_LIBRARY_PATH") else libs)
    rows, errors = [], []
    with tempfile.TemporaryDirectory(prefix="rune-align-") as temp:
        directory = args.tree_dir or Path(temp)
        directory.mkdir(parents=True, exist_ok=True)
        for scene in args.scenes or names:
            file = directory / f"{scene}.json"
            run = subprocess.run([*cmd, "--scene", scene, "--tree", str(file)], env=env, capture_output=True, text=True)
            try:
                if run.returncode:
                    raise ValueError(f"Rune exited {run.returncode}: {run.stderr.strip()[-1000:]}")
                rows += check_tree(scene, json.loads(file.read_text()))
            except (OSError, ValueError, json.JSONDecodeError) as error:
                errors.append({"scene": scene, "error": str(error)})
    new = [r for r in rows if (r["scene"], r["path"], r["side"], r["text"]) not in baseline]
    if args.update_baseline:
        args.baseline.parent.mkdir(parents=True, exist_ok=True)
        args.baseline.write_text(json.dumps({"violations": rows}, indent=2) + "\n")
    if args.json:
        print(json.dumps({"violations": rows, "new_violations": new, "errors": errors, "scenes": args.scenes or names}, indent=2))
    else:
        for r in new:
            print(f"{r['scene']} {r['path']} {r['side']} {r['gap_px']:.2f}px {r['text']!r} [container {r['container']}]")
        for e in errors:
            print(e["error"], file=sys.stderr)
        print(f"rune-align: {len(rows)} violation(s), {len(new)} new; {len(errors)} scene error(s)", file=sys.stderr)
    return int(bool(new or errors))


if __name__ == "__main__":
    raise SystemExit(main())
