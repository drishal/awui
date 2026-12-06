# Phase 0 spikes: Rune vs GPUI + gpui-component

Two standalone demo apps. Both show the same screen: inbox (300 rows), streaming
markdown/code/diff chat, glass composer with IME input, awui tool card spring,
liquid progress + context ring, effort slider, approval-stack exit, queue-pill
FLIP morph + popup morph, backdrop blur (or a tagged solid fallback), ripple,
and an FPS / frame-time overlay. The spec is in
`/workspace/plans/rust-port/run/demo-spec.md` (box only).

These crates are NOT part of the root Cargo workspace (it excludes them). Each
has its own `Cargo.lock`. They are throwaway. The owner picks the toolkit.

| | `crates/spike-rune` | `crates/spike-gpui` |
|---|---|---|
| Kit | Rune `dev` @ `9e142df3` (git, MIT) | `gpui-kit` 0.12.0 (gpui-component on gpui-pre, Apache-2.0) |
| Toolchain | 1.99.1 (pinned by `rust-toolchain.toml`) | stable (1.100.1 tested) |
| Wayland | native (Rune's winit fork); X11 only if `WAYLAND_DISPLAY` is unset | native (gpui-pre Wayland client); X11 fallback |
| Fractional scale | per-frame `scale()`, glyph re-raster on change | `wp-fractional-scale-v1` |
| Backdrop blur | real blur; drops while streaming/scrolling, back 600 ms after | none in the kit: solid glass + "no blur" tag |

## 1. Get the code

```sh
git clone https://github.com/drishal/awui.git   # or, in an existing clone:
cd awui
git fetch origin rust
git switch rust          # first time: git switch -c rust --track origin/rust
```

## 2. System packages (x86_64)

Arch:

```sh
sudo pacman -S --needed rustup base-devel clang pkgconf \
  wayland libxkbcommon vulkan-icd-loader mesa fontconfig freetype2 \
  libx11 libxcb libxrandr libxi libxcursor
# plus your GPU's Vulkan driver: vulkan-radeon | vulkan-intel | nvidia-utils
rustup default stable
```

NixOS (shell for building; attr names):

```sh
nix-shell -p rustup pkg-config clang wayland libxkbcommon vulkan-loader \
  fontconfig freetype xorg.libX11 xorg.libxcb xorg.libXrandr xorg.libXi xorg.libXcursor
# Runtime: hardware.graphics.enable = true; both apps dlopen libwayland-client,
# libxkbcommon and libvulkan, so export LD_LIBRARY_PATH inside the shell if needed:
export LD_LIBRARY_PATH=$(nix eval --raw nixpkgs#wayland)/lib:$(nix eval --raw nixpkgs#libxkbcommon)/lib:$(nix eval --raw nixpkgs#vulkan-loader)/lib:$LD_LIBRARY_PATH
```

## 3. Build and run

Release builds are what you should compare (debug builds animate worse).
A clean release build needs about 2 GB RAM (Rune) / 3 GB (GPUI) at `-j4`.

```sh
# Rune (rustup fetches 1.99.1 on first build)
cd crates/spike-rune
cargo build --release
./target/release/spike-rune

# GPUI + gpui-component
cd ../spike-gpui
cargo build --release
./target/release/spike-gpui
```

(Each crate is its own workspace, so its binary is in `crates/spike-*/target/release/`
unless you set `CARGO_TARGET_DIR`.)

Run on Hyprland, native Wayland:

```sh
echo $WAYLAND_DISPLAY        # must be set, e.g. wayland-1
unset DISPLAY                # optional: proves no XWayland fallback
# from the repo root:
crates/spike-rune/target/release/spike-rune
crates/spike-gpui/target/release/spike-gpui
```

Force X11/XWayland for a comparison: `env -u WAYLAND_DISPLAY DISPLAY=:0 crates/spike-rune/target/release/spike-rune`.
Hyprland fractional scale is per monitor (`monitor=DP-1,3840x2160@60,0x0,1.5`).
Drag the window between the 4K and the 1080p monitor: the overlay shows the new
scale and refresh; text must stay sharp.

## 4. Keys and flags (same in both)

| Key / flag | Action |
|---|---|
| F12 or Ctrl+Shift+F | toggle the FPS / frame-time overlay (starts visible) |
| F11 | toggle reduced motion |
| F10 | pause / resume the stream |
| Tab / Shift+Tab, Enter/Space, Esc | keyboard focus, activate, close popup |
| `--bench 30` | run 30 s, print frame-time JSON (p50/p95/p99/max, missed), exit |
| `--reduced-motion` | start with motion off |
| `--no-stream` | no streaming (idle measurement) |
| `--shot file.png` | screenshot and exit (GPUI: X11 only; on Wayland use `grim`) |

Measure on your box (optional):

```sh
crates/spike-rune/target/release/spike-rune --bench 30 > rune-bench.json
crates/spike-gpui/target/release/spike-gpui --bench 30 > gpui-bench.json
# memory: PSS of the running app
grep Pss /proc/$(pgrep -n spike-rune)/smaps_rollup
```

Things to check by hand: text quality at 1.0 / 1.5 / 2.0 scale, monitor switch,
smoothness of the card spring, morph and exit at 144/60 Hz while streaming,
blur over the moving transcript (Rune), IME (fcitx5) in the composer, Orca.

More detail per kit: `crates/spike-rune/README.md`, `crates/spike-gpui/README.md`.
Box measurements: `/workspace/plans/rust-port/phase0-result.md`.
