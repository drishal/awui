# spike-gpui — Phase 0 demo screen (GPUI + gpui-component)

One screen to compare against `spike-rune` on the owner's Hyprland box.
Same content, sizes, timings and colours. Dark awui theme.

## Which GPUI path, and why

This crate stays on `gpui-kit` 0.12.0 (gpui-component on gpui-pre), not on the plain
`gpui = "=0.2.2"` that `pi-gpui` pins. gpui-kit builds and runs here and on the owner's
box once the devenv compiler is fixed (`devenv.nix` now puts only the wrapped clang on
PATH); moving to 0.2.2 would drop gpui-component's widgets and every `Div` helper this
crate uses, i.e. a rewrite of the whole spike, for no measured gain. The idle CPU the
owner saw (~34 %) was ours, not the kit's: `frame_tick` asked for an animation frame
unconditionally, so a still window repainted at the refresh rate. It now asks only while
something animates (`cards.tick`/`fx.tick` report whether a frame would differ), and
`--no-stream` also stops the periodic loops. Release build, Xvfb 1280x800, software X
raster: idle 1.0 % of one core over 30 s with PSS 160 MB flat (was ~34 %); streaming
41 % of one core, PSS 163 MB — the raster cost of 60 fps at 1280x800 without a GPU.

## Build

Standalone Cargo workspace. Do not add to the root `Cargo.toml`.

```bash
# From a clean clone, at the repo root (this crate is standalone,
# not a member of any parent workspace):
cd crates/spike-gpui
flock /tmp/awui-cargo.lock cargo build -j4            # debug
flock /tmp/awui-cargo.lock cargo build --release -j4  # release (stripped)
flock /tmp/awui-cargo.lock cargo test -j4             # unit tests (sim + curves)
./target/debug/spike-gpui --shot /tmp/shot.png --shot-after 1500
```

Toolchain: rustup stable 1.100.1 (no rust-toolchain.toml pin).

### Arch (x86_64)

```bash
sudo pacman -S --needed vulkan-icd-loader wayland xorg-server-xvfb \
  fontconfig ttf-inter ttf-jetbrains-mono
```

System Vulkan driver as usual (e.g. `vulkan-radeon`, `vulkan-intel`).
Headless smoke: `Xvfb :99 -screen 0 1920x1080x24` + `DISPLAY=:99`, or
llvmpipe: `VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json`.

### NixOS (x86_64)

System packages by attr name: `vulkan-loader`, `wayland`, `xorg.xvfb`,
`fontconfig`, `inter`, `jetbrains-mono`. The demo embeds its own Inter +
JetBrains Mono copies under `assets/fonts/`, so system fonts are a fallback only.
`nixpkgs` provides Playwright browsers; not needed here.

### Run

```bash
./spike-gpui [--bench <s>] [--shot <file> [--shot-after <ms>] [--script flight|drag|collapse]]
             [--reduced-motion] [--no-stream]
```
Run from `crates/spike-gpui` with the binary at `./target/debug/spike-gpui`
or `./target/release/spike-gpui`. Copies under `assets/fonts/` travel with
the repo; no absolute paths needed. (`CARGO_TARGET_DIR` may point elsewhere;
`$HOME/.cargo/bin` on PATH for rustup.)

Wayland first, then X11, then headless (kit order). Force Wayland:

```bash
WAYLAND_DISPLAY=weston-x11 ./spike-gpui
```

Force X11: unset `WAYLAND_DISPLAY`, set `DISPLAY=:99`. No scale env var:
fractional scale comes from `wp-fractional-scale-v1` automatically.
`RUST_LOG` is not read (no logging dependency).

## Keys

F12 (or Ctrl+Shift+F): FPS overlay. F11: reduced motion. F10: pause stream.
Tab / Shift+Tab: focus (accent ring). Enter/Space: activate. Esc: close popup.
Arrows: liquid bar ±10%, effort slider one stop.

## Flags

`--bench <s>`: run N s, print JSON
(fps_avg, frame p50/p95/p99/max, missed, frames, refresh_hz), exit.
`--shot <png> [--shot-after <ms>]`: capture the window via X11, exit.
On Wayland it exits 2 ("use grim"): the kit has no window capture API
(`PlatformHeadlessRenderer` is test-gated).
`--script flight|drag|collapse`: deterministic demo action at t=1 s for
evidence shots (flight→transcript, thumb stop 2→4, card closes).
`--reduced-motion`: all motion off. `--no-stream`: freeze the feed.

## Real vs faked

Real: window, theme, fonts, inbox list (300 rows, virtualized), streaming
markdown renderer (headings/bold/italic/code/Rust colours/diff), composer
`Input` (IME-capable), tool card spring, liquid bar/ring canvas, effort sim
(ported 1:1, same constants), approval exits (leaving lists), queue flight
(measured anchors), popup morph, ripples, FPS overlay (kit refresh/scale).
Faked: content (synthetic script, no harness); backdrop blur (solid fallback
+ "no blur" tag, kit has no such primitive); screenshot path (X11 only).

## Spec status

Window 1280x800, title, dark theme, Inter + JetBrains Mono (OFL, embedded
from `assets/fonts/` (OFL texts beside them)): done. Layout 300/center/340:
done. Inbox 300 rows + 3 pulsing (2.6 s): done (kit `MessageScroller`; the
core `uniform_list` renders nothing in this tree — recorded, not worked
around). Streaming ~40 tok/s (25 ms tick x 4 chars), cap 200, auto-scroll:
done (timer-driven; messages turn over every ~4-5 s at this rate). Composer
IME: real `Input`, text-input-v3 verified in kit source, seat test on owner box.
done (kit `Collapsible` + canvas chevron). Liquid + context ring: done.
Effort sim + neck: done (port + tests). Approval exit + glide: done.
FLIP + popup morph: done. Blur: solid fallback, tagged. Ripple: done.
Reduced motion: done (kit global + manual gating). Overlay: done.
Keys/flags: done. Wayland + fractional scale: code-verified + smoke-tested
on weston-x11; scaled-seat verification on owner box. Headless weston
panics in kit code (no wl_seat, `platform.rs:384`) — recorded. a11y:
keyboard path + rings + roles done; `accesskit_unix::Adapter` wired in kit;
Orca run on owner box. Release + measurements + shots: done, below.

## Animation table (v2 §8) — measured verdicts

| Effect | Verdict |
|---|---|
| Spring token shapes | exact / S — stops pasted verbatim, unit-tested |
| Collapse unfurl + unmount | close / S — kit `Collapsible` + motion_id (measured reveal) |
| Liquid `--filled` + loops | close / S — canvas + tick driver |
| Effort sim + neck path | close / M — 1:1 port, `PathBuilder`, 4 tests pass |
| Backdrop blur + settle | hard, solid tier / M — no kit primitive, verified absent |
| Pane/width springs, dock | close / S — static layout, no width anims needed |
| Chevron rotate | exact / S — canvas, pasted spring |
| Pulses/shimmer/fades | exact / S — shared 2.6 s clock, `repeat`-free tick |
| Exit/unmount | close / S–M — leaving lists (no kit presence use; presence exists in `gpui-base`) |
| Hero-grid canvas | close / S — canvas available, not in spec screen |
| FLIP/queue-glide/popup | close / M — measured anchors + spring easing, per-flight code |
| Ripple | close / S — canvas overlay |
| 120 Hz under load | hard — full-tree repaint per frame; 21 fps lavapipe (see below) |
| Reduced motion | close / S — kit `set_reduce_motion` + manual gates |

## Measurements (headless box, software rendering — not a real GPU)

- Clean release build `-j4`: 239 s wall, peak ~3041 MiB summed RSS.
- Stripped binary: 43,937,376 bytes (~44 MB).
- Cold start to first painted frame: ~0.31 s (3 runs).
- Idle PSS (`--no-stream`, 30 s): ~160 MB, CPU 1.0% of one core (was ~34% before frames
  were requested only while something animates).
- Streaming PSS (30 s): ~163 MB, CPU 41% of one core (software X raster).
- `--bench 30`: 21 fps avg, p50 48.0 ms, p95 48.5, p99 53.9, max 121.8,
  missed 0, refresh 0 Hz (Xvfb reports no interval).
- Shots (1280x800, <500 KB): shot-initial (collapsed), shot-card-expanded,
  shot-midmorph (flight bubble), shot-slider-drag (thumb + neck),
  shot-reduced.
