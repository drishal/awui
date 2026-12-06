# Phase 0 spikes: Rune vs GPUI + gpui-component

Two standalone demo apps. Both show the same demo: a 300-session list, a streaming
markdown/code/diff chat, a glass composer with IME input, awui's tool card spring,
liquid progress + context ring, effort slider, approval-stack exit, queue-pill FLIP
morph + popup morph, backdrop blur (or a tagged solid fallback), ripple, and an
FPS / frame-time overlay. The spec is in `run/demo-spec.md` of the rust-port plan,
not in this repo.

`spike-rune` draws the demo inside awui's own shell, taken from this repository's
web UI: the 292 px sidebar with folded session groups, the tab strip, the breadcrumb
header, the 960 px chat column and its composer glass. The demo-only controls live
in a spike panel behind `F9`; the HUD stays top-right. Colours, radii, type sizes and
the icons come from `src/web/styles/` and `src/web/icons.tsx`, so the still can be
compared with the browser side by side. `spike-gpui` keeps its plain demo layout.

These crates are NOT part of the root Cargo workspace (it excludes them). Each
has its own `Cargo.lock`. They are throwaway. The owner picks the toolkit.

| | `crates/spike-rune` | `crates/spike-gpui` |
|---|---|---|
| Kit | Rune `dev` @ `9e142df3` (git, MIT) | `gpui-kit` 0.12.0 (gpui-component on gpui-pre, Apache-2.0) |
| Toolchain | devenv: 1.99.1 via rust-overlay; rustup: stable | stable (1.100.1 tested) |
| Wayland | native (Rune's winit fork); X11 only if `WAYLAND_DISPLAY` is unset | native (gpui-pre Wayland client); X11 fallback |
| Fractional scale | per-frame `scale()`, glyph re-raster on change | `wp-fractional-scale-v1` |
| Backdrop blur | real blur; drops while streaming/scrolling, back 600 ms after | none in the kit: solid glass + "no blur" tag |

## 1. NixOS / devenv (fish)

The root `devenv.nix` supplies rustc, `pkg-config`, clang/libclang, fontconfig,
freetype, and the Wayland/X11/Vulkan libraries. It sets `LIBCLANG_PATH` and
`LD_LIBRARY_PATH` for both build and run time, including `/run/opengl-driver/lib`.
No manual `nix eval` is needed.

Run every command from the repo root. Fish does not run a bare relative path, so
binaries start with `./`.

```fish
devenv shell
cargo build --release --manifest-path crates/spike-rune/Cargo.toml
cargo build --release --manifest-path crates/spike-gpui/Cargo.toml
./crates/spike-rune/target/release/spike-rune
./crates/spike-gpui/target/release/spike-gpui
```

Release builds are what you should compare (debug builds animate worse). A clean
release build needs about 2 GB RAM (Rune) / 3 GB (GPUI) at `-j4`.

On Hyprland, `WAYLAND_DISPLAY` must be set. To prove there is no XWayland
fallback, erase `DISPLAY` in the fish shell:

```fish
echo $WAYLAND_DISPLAY        # e.g. wayland-1
set -e DISPLAY
./crates/spike-rune/target/release/spike-rune
./crates/spike-gpui/target/release/spike-gpui
```

You can keep `DISPLAY` and remove it for one command instead:

```fish
env -u DISPLAY ./crates/spike-rune/target/release/spike-rune
```

Force X11/XWayland for a comparison:

```fish
env -u WAYLAND_DISPLAY DISPLAY=:0 ./crates/spike-rune/target/release/spike-rune
```

Hyprland fractional scale is per monitor (`monitor=DP-1,3840x2160@60,0x0,1.5`).
Drag the window between the 4K and the 1080p monitor: the overlay shows the new
scale and refresh; text must stay sharp.

## 2. Arch / non-devenv (fish)

```fish
sudo pacman -S --needed rustup base-devel clang pkgconf \
  wayland libxkbcommon vulkan-icd-loader mesa fontconfig freetype2 \
  libx11 libxcb libxrandr libxi libxcursor
# plus your GPU's Vulkan driver: vulkan-radeon | vulkan-intel | nvidia-utils
rustup default stable
```

Then use the same commands as above, from the repo root:

```fish
cargo build --release --manifest-path crates/spike-rune/Cargo.toml
cargo build --release --manifest-path crates/spike-gpui/Cargo.toml
./crates/spike-rune/target/release/spike-rune
./crates/spike-gpui/target/release/spike-gpui
```

Each crate is its own workspace, so its binary is in
`crates/spike-*/target/release/` unless you set `CARGO_TARGET_DIR`.

## 3. Keys and flags (same in both)

| Key / flag | Action |
|---|---|
| F9 | Rune only: show or hide the spike panel (the tool card, liquid bar, ring, effort slider, approvals, shared element). Closed at launch; `--spike-panel` opens it |
| F12 or Ctrl+Shift+F | toggle the FPS / frame-time overlay (starts visible) |
| F11 | toggle reduced motion |
| F10 | pause / resume the stream |
| Tab / Shift+Tab, Enter/Space, Esc | keyboard focus, activate, close popup |
| `--bench 30` | run 30 s, print frame-time JSON (p50/p95/p99/max, missed), exit |
| `--reduced-motion` | start with motion off |
| `--no-stream` | no streaming (idle measurement) |
| `--shot file.png` | screenshot and exit (GPUI: X11 only; on Wayland use `grim`) |

Measure from the repo root (optional):

```fish
./crates/spike-rune/target/release/spike-rune --bench 30 > rune-bench.json
./crates/spike-gpui/target/release/spike-gpui --bench 30 > gpui-bench.json
# memory: PSS of the running app
grep Pss /proc/(pgrep -n spike-rune)/smaps_rollup
```

Things to check by hand: text quality at 1.0 / 1.5 / 2.0 scale, monitor switch,
smoothness of the card spring, morph and exit at 144/60 Hz while streaming,
blur over the moving transcript (Rune), IME (fcitx5) in the composer, Orca.

More detail per kit: `crates/spike-rune/README.md`, `crates/spike-gpui/README.md`.
The original test box's measurements are in the rust-port plan
(`phase0-result.md`), not in this repo.
