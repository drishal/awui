# spike-rune — awui's own screen on Rune

The same demo as `crates/spike-gpui`, so the owner can compare the two kits by hand on Hyprland.
This one is drawn as awui's real shell: the 292 px sidebar with its three folded session groups, the
tab strip of open chats, the breadcrumb header, the centred chat column (960 px) and its glass
composer. The demo-only controls (tool card, liquid bar, context ring, effort slider, approvals,
shared-element morph) sit in a spike panel on the right behind `F9`, and the frame HUD stays in the
top-right corner.

Colours, radii, spacing and type sizes are awui's own (`src/web/styles/tokens.css`, `sidebar.css`,
`session-tabs.css`, `header.css`, `conversation.css`, `composer.css`, `glass.css`), the motion values
are its (`styles/motion.css`, `fluid-progress.css`, `effort-spring.ts`, `backdrop-live.ts`), and the
icons are its 16 px stroke paths from `src/web/icons.tsx`, drawn with `Shape::stroke_svg` — no icon
font, no glyph that may be missing. Pin: Rune `9e142df3d93a4c37df15a0b42393498d928f0f01` (`dev`);
toolchain `stable` (devenv builds 1.99.1).

## Build and run

The crate is a standalone Cargo workspace with its own `Cargo.lock` and its own target dir.

```sh
cd crates/spike-rune
export CARGO_TARGET_DIR=/workspace/rust-cargo-target/spike-rune   # any writable path
flock /tmp/awui-cargo.lock cargo build -j4                        # first build: ~1.6 min clean
cargo run -j4                                                     # the demo window
```

The toolchain file selects `stable`. rustup uses its current stable toolchain here,
so it does not fetch a second 1.99.1 with a different glibc inside this directory.

### x86_64 Arch

```sh
sudo pacman -S rustup base-devel libxkbcommon wayland mesa vulkan-icd-loader vulkan-swrast
rustup default stable
# then the build above
```

`vulkan-swrast` (lavapipe) is only needed on a machine without a Vulkan driver; the app renders on
the GPU adapter Rune picks, and falls back to the CPU painter for an opaque window when no Vulkan
driver exists.

### NixOS
Run `devenv shell` at the repo root. The root `devenv.nix` supplies Rust, pkg-config,
clang/libclang, fontconfig, and the Wayland/X11/Vulkan libraries. Keep
`hardware.graphics.enable = true` in the system config.

The toolchain file selects `stable`, so rustup does not fetch a second 1.99.1 with a different glibc.
`libwayland-client` and `libxkbcommon` are dlopened at run time; the shell sets `LD_LIBRARY_PATH`.

### Environment

| Variable | What it does |
|---|---|
| `WAYLAND_DISPLAY` | The Wayland socket. Set, the window is native Wayland; unset, winit falls back to `DISPLAY` (X11/XWayland). |
| `DISPLAY` | X11 or XWayland. Leave both unset and the window fails to open (headless), which is what `--shot`/`--bench` use. |
| `RUST_LOG` | Rune logs little; `RUST_LOG=rune=debug` is not wired to its diagnostics. Use `RUNE_MOTION_TRACE=/tmp/trace.jsonl` for motion tracing and `RUNE_PERF_WARN=0` to silence the launch-time warnings. |
| `VK_ICD_FILENAMES` | Pick a Vulkan ICD (e.g. `/usr/share/vulkan/icd.d/lvp_icd.json` for lavapipe on a headless box). |
| `WAYLAND_DEBUG=1` | Wayland protocol trace, for a fractional-scale or IME investigation. |

## Keys

| Key | Action |
|---|---|
| `F9` | Show or hide the spike panel: the tool card, liquid bar, context ring, effort slider, approvals and the shared-element demo. Closed at launch (or open with `--spike-panel`). |
| `F12` / `Ctrl+Shift+F` | Show or hide the frame overlay (FPS, p50/p95/max frame time, missed frames, refresh rate, scale, window size). It sits below the chat header, over the transcript's top-right corner, so the header's own toolbar stays reachable. |
| `F11` | Toggle reduced motion (all Rune motion off; the overlay says which). The system setting is honoured too. |
| `F10` | Pause or resume the synthetic stream. |
| `Tab` / `Shift+Tab` | Move focus through every control; the focus ring is drawn on the focused element. |
| `Enter` / `Space` | Activate the focused control (the composer sends on `Enter`). |
| `←` / `→` | Move the effort slider by one stop when it is focused. |
| `Esc` | Close the model menu. |

## Flags

| Flag | What it does |
|---|---|
| `--bench <seconds>` | Run the stream and the loops headless on a fixed 60 Hz virtual clock, then print one JSON line: frame-time p50/p95/p99/max, frames over the 16.67 ms budget, average FPS. |
| `--shot <file.png> [--shot-after <ms>]` | Render headless and save a PNG, then exit. `--shot-after` defaults to 800 ms. It is Rune's `--snap` + `--at` path (offscreen GPU render, read back to a PNG); `--scale 1` gives a 1280×800 still. |
| `--reduced-motion` | Start with reduced motion on. |
| `--spike-panel` | Start with the spike panel open. |
| `--size <WxH>` | Rune's own window size; `1280x1100` shows a whole turn for review stills. |
| `--no-stream` | No synthetic streaming or loops; the seeded transcript stays still (used for stills and idle measurement). |
| `--native --snap <f> --at <s>` | Rune's own flags, passed through: render in a real window and snapshot it. Used here to prove a native Wayland window at scale 2. |
| `--tree <f>`, `--script <f> [--frames N] [--out dir] [--strip f]` | Rune's headless element tree and scripted input, passed through unchanged (`scripts/*.json` here). |

`--scene <name>` starts from a prepared state: `card` (tool card open), `menu` (model menu open),
`reduced` (reduced motion, card open), `empty` (no approvals, the queued pill already flown),
`spike` (spike panel open, card open) and `tool` (one short turn with the transcript's tool row
open, for the spring disclosure).

## What is real, what is synthetic

| Part | Real? |
|---|---|
| Sidebar | awui's layout with synthetic titles/subtitles: 300 sessions in three folded groups (Working / Done / Idle), three working rows with the 2.6 s `LoopSpec::opacity` pulse. One virtual list holds the group heads and the rows, so a fold keeps its head. |
| Transcript | Synthetic Markdown, 40 chunks a second, capped at 200 messages, `stick_bottom`. A turn starts only after the previous answer settled plus a 2 s gap, so the two never overlap. Each answer is its own message and streams into itself: prose through `rune_kit::Markdown`, a fenced block as a hand-drawn panel with line numbers, a pipe table as a table with a label band, and the line still being typed as plain text under the last complete block. The diff block is hand-drawn rows, not the kit's `DiffView`. |
| Composer | A real `rune::TextEdit` through `rune_kit::TextInput`, so typing, selection, clipboard, undo and IME all work. Enter sends; Shift+Enter adds a line. |
| Backdrop blur | Real `El::backdrop_blur` (a GPU backdrop pass over the window's own content), 6 σ (= CSS `blur(12px)`), gated off while a run streams or a scroll settles for 600 ms, and a solid tier with a `no blur` tag while gated. |
| Effort slider | The real port of `effort-spring.ts`: 1/120 s semi-implicit Euler for bead, droplet, wobble and wash; the neck path is the *same SVG path string* the browser builds, parsed by `rune::Path::from_svg`. |
| Tool card, approvals, progress bar, ring, morph, ripple | Real motion on Rune's retained scene (growth stack, presence, matched geometry, loops); the content is synthetic. |
| Harness | None. This spike talks to no server; the streaming is local. |

## Spec item by item

Status: **done**, **partial** (with the reason), **missing** (with the reason).

| Spec item | Status | Notes |
|---|---|---|
| 1280×800 window, resizable, title, dark awui theme | done | `AppSpec::new(…, (1280.0, 800.0), …)`, `Theme::dark()` from `src/web/styles/tokens.css`, drawn as the web UI's own shell (sidebar, tabs, header, chat column, composer). |
| One UI font + one mono font, same files as the other spike | done | Inter + JetBrains Mono, SIL OFL 1.1, `assets/fonts/`, passed as `AppSpec::fonts` + `families`. |
| Left column ~300 px with 300 rows | done | `--sidebar-w` 292 px, `virtual_rows(300 + 3 heads, 54.0, …)`; each row carries its title, time, harness, subject and status dot. |
| 2.6 s working pulse on 3 rows | done | `LoopSpec::opacity(2.6, 0.0, 0.55, 1.0)` — the animation loops without re-running the view. |
| Smooth scroll | done | Wheel, drag and keyboard paging; the list is virtualized (539 layout nodes with 300 rows). |
| Streaming transcript, ~40 tokens/s, cap 200 | done | `feed::Player` and `feed::Stream` (40 chunks/s), `TURN_GAP_SECONDS = 2.0` after a settled answer, `MAX_MESSAGES = 200`. Unit tests: no duplication, the next turn waits for the answer, a later prompt cannot take a running answer's tokens, a pause never dumps the rest, mid-stream text splits at line boundaries. |
| Markdown: headings, bold/italic, inline code, bullets | done | `rune_kit::Markdown`, plus GFM task-list checkboxes. |
| Table with a header row in the stream | done | `feed::Block::Table` draws the label band, the 2 px rule and one row per record. |
| Fenced code with line numbers in a rounded panel | done | `feed::Block::Code`: a `--code-bg` panel, the language and its line count in the header, a gutter number per line. |
| Collapsed tool row that expands with the spring | done | "Worked for 2s · Used 9 tools" opens onto the tool kinds (grep / thought / edit) and the diff on `--spring`; `--scene tool` starts it open. |
| Fenced Rust block with syntax colours | done | `rune-kit`'s built-in `rune-highlights` highlighter (34 languages for Rust, 80 total). |
| Small diff block with +/− colours | done | Hand-drawn rows (add = `ok` tint, remove = `danger` tint). The kit's full `DiffView` exists and was not used: the spec asks for a small block, and `DiffView` needs a `DiffState` in the app. |
| Auto-scroll at bottom | done | `ScrollSpec::stick_bottom()`, with a spacer as the last row so the dock never covers the tail. |
| Glass composer dock, blur 12 px + saturate, over the moving transcript | partial | `backdrop_blur(6.0)` is the CSS 12 px blur (σ = radius/2). Saturation has no Rune equivalent on a backdrop pass: the tint stands in for it. Blur drops while streaming/scrolling, returns 600 ms after; the solid tier plus a `no blur` tag shows while gated. |
| IME-capable input | partial | `rune_edit::TextEdit` in a `TextInput`, with Rune's own Wayland `zwp_text_input_v3` bridge behind it (see "IME" below). No seat and no fcitx5/ibus on this box, so a composition session could not be driven; the preedit/commit path is Rune's code, not this app's. |
| Right column (the spike panel) | done | 300 px behind `F9`, one growth stack, scrollable, awui's card face. |
| Tool card: chevron, click/Space expand, spring unfurl, measured height, content fade | done | Column is a growth stack; the body is a row whose height glides on awui's `--spring` and is measured, and the chevron is a rotated vector path (never a scaled glyph). |
| Liquid progress bar: `--filled` spring, surface wave/meniscus, ring swell, loop 0–100 | partial | The fill springs on awui's `--spring` and loops 0 ↔ 100 % every 2.4 s with a meniscus cap. The CSS `fluid-surface`/`ring-swell` keyframes are not ported 1:1: the meniscus is a static lighter cap, and the ring's swell is a plain arc. Reason: those are CSS keyframe effects on an `@property`; reproducing them needs one more custom-animation pass, which the spike did not need to judge the kit. |
| Context bar/ring at ~61 % with the fluid effect | partial | Real arc geometry with the share in the middle; the fluid meniscus is the same simplified cap. |
| Effort slider: drag a thumb across 5 stops, port `effort-spring.ts` | done | `src/effort.rs` is a straight port (same constants, same 1/120 s integration, same `neckPath`), with 6 unit tests. Dragging, click-to-a-stop, landing wobble and stop ringing all work. |
| Neck path: "if the kit lacks a custom path API, draw the closest you can and record it" | done | **The kit has one**: `rune::Shape::fill_path` + `Path::from_svg`. The browser's path *string* is fed straight in, so the silhouette is not approximated. This was the plan's one open Rune question (§8) and it is answered yes. |
| Approval stack of 3, Approve/Deny, exit with fade + collapse, others glide up | done | Removing a card is presence + a transition (`offset(0,-8)` + opacity) on the exit curve; the growth stack moves the rest up. |
| Morph/FLIP: queued prompt pill flies into the transcript and resizes | done | `El::matched("queue-pill")` + `matched_motion`; only one side is mounted per commit. Verified by frame-by-frame tree rects (the target travels 659→697 x while it resizes). It lands just above the composer rather than at the very top of a 200-message thread, because `stick_bottom` means the top is off-screen — this is a deliberate, documented difference. |
| Popup menu that morphs from its button | partial | Anchored popup with a scale 0.96 + opacity spring and the exit curve. A true FLIP of the panel's own box (awui's `usePopupMorph` slides along the facing edge) is not done; Rune's anchor + transition gives the same feel but not the panel-to-panel glide. |
| Ripple on button press | done | Ink circle at the press point, growing 12 → 58 pt and fading over 450 ms, driven from the press's own pointer coordinates. Only on the send button. |
| Reduced motion: F11 + system setting, all motion off | done | `Cx::reduced_motion(s.reduced || cx.system_reduced_motion())`; Rune replaces travel/scale/blur with the 0.18 s `REDUCED_FADE` and grows/settles immediately. |
| Overlay: FPS, frame time p50/p95/max over 2 s, missed frames, refresh, scale, window size, F12 | done | `App::on_frame_encoded` feeds `src/frames.rs` (a 240-frame ring); `poll` copies a snapshot 5×/s. Missed frames count refresh periods skipped at the reported refresh rate. |
| F11 reduced motion (state shown in overlay) | done | |
| F10 pause/resume streaming | done | |
| Tab/Shift+Tab focus, visible ring, Enter/Space, Esc closes popup | done | Verified with scripted Tab: the ring is drawn on the focused control; `Esc` closes the menu via `El::on_escape`. |
| `--bench`, `--shot`/`--shot-after`, `--reduced-motion`, `--no-stream` | done | See the flags table. |
| Native Wayland first | done | Verified: a native Wayland window under headless Weston (Vulkan lavapipe). X11 is winit's fallback, not a separate backend of ours. |
| Fractional scaling 1.25/1.5/1.75/2.0, crisp text | partial | Integer scale 2.0 verified (native window, 2560×1600 device px, 1280×800 points). 1.25/1.5/1.75 could not be verified here: no compositor with `wp_fractional_scale_v1` is available (weston's headless output takes an integer scale). Rune re-rasterizes glyphs on a scale change and the app re-reads `Tx::scale()` each poll, so the overlay follows a monitor change; a real monitor switch is unverified. |
| Accessibility: keyboard-only, focus ring, AccessKit/AT-SPI | partial | Keyboard path and focus ring verified. AccessKit exposes the tree: roles `text-input` (name "Message", placeholder, `set-value`/`set-text-selection` actions), `slider` (name "Effort", range 0–4 step 1), `menu-item` ×4, `check-box` ×3 with states, `list`/`list-item`, `heading`. **No end-to-end screen-reader check**: Orca is not installed, and neither is `pyatspi`/`accerciser`; only `at-spi2-registryd` and `at-spi-bus-launcher` are present. |

## IME on Wayland

Rune's Wayland host implements `zwp_text_input_v3` itself (`crates/rune/src/platform/ime/`), binding
it per seat. It
enables the text-input on focus, forwards `preedit_string`/`commit_string`/`delete_surrounding_text`
into `rune_edit::TextEdit`, and puts the preedit key into the field so the caret and the selection
follow the composition. `Return` and `Escape` during a composition stay inside the input method
(`crates/rune/README.md`, "Key routing" steps 1 and 10). Nothing in this app has to opt in; the
composer is an ordinary focused `TextInput`.

**Not verified here, and precisely why**: this box has no seat. Headless Weston advertises
`zwp_text_input_manager_v1` but creates no keyboard/seat, so a `WAYLAND_DEBUG=1` trace of a 4 s run
shows the global and **no** `zwp_text_input_v3` object at all (Rune binds the text input per seat).
fcitx5 and ibus are not installed either. On Hyprland, run with `WAYLAND_DEBUG=1` and look for
`zwp_text_input_v3.enable` / `.set_cursor_rectangle` / `.commit`, then type with fcitx5 in the
composer. X11 IME goes through winit's own XIM path; Rune's own IME work is the Wayland one.

## Measurements (software rendering on a headless box; not representative of a real GPU)

Every number below is **software rendering on a headless box** (8 cores, 15 GB, no GPU, Vulkan
lavapipe, weston `headless-backend` at scale 2 where a window is involved). Not representative of a
real GPU.

| Measurement | Value | How |
|---|---|---|
| Clean release build, `-j4` (thin LTO) | 4 min 58 s | `cargo build --release` |
| Peak build RSS, release relink (thin LTO + `rust-lld`) | **1 911 MiB** | `scripts/measure-build.sh` (sampled 4 Hz over the process tree) |
| Clean dev build, `-j4`, 324 crates | 96.2 s | same script |
| Stripped release binary | **42.9 MiB** | `file` reports "stripped"; `strip --strip-all` changes nothing |
| Cold start to first frame (native Wayland, scale 2) | GPU init 338 ms, first frame 89 ms after it | Rune's own `--native --snap` summary |
| Idle PSS, window open, no streaming (`--no-stream`) | **146.5 MiB** (150 042 KiB), flat over 30 s | `/proc/<pid>/smaps_rollup` |
| Idle CPU, same 30 s | **3.1 %** of one core (92 ticks at 100 Hz) | `/proc/<pid>/stat` |
| PSS while streaming, 30 s | **141.7 MiB** peak (145 072 KiB) | `/proc/<pid>/smaps_rollup`, sampled 1 Hz |
| CPU while streaming (software raster, 2560×1600) | ~16 % of one core | `/proc/<pid>/stat` |
| `--bench 30` (headless runtime, app CPU only), awui-look layout | p50 **1.31 ms**, p95 1.86, p99 2.09, max 24.3; 2 frames over the 16.67 ms budget; 889 "fps" = 1/frame-cost | `spike-rune --bench 30` |
| `--bench 1 --no-stream` | p50 1.27 ms, p95 3.03, max 4.53 | same |
| Windowed frame CPU, 1280×800 at scale 2 (lavapipe) | p50 34–41 ms, p95 48–79 ms | Rune's `--native --snap` summary |

Read the two frame-time rows together: `--bench` is the app's own build + layout + instance work with
no rasterization, and the windowed numbers add lavapipe filling 2560×1600 device pixels. **Neither
says anything about 120 Hz on a real GPU.** What it does say is that the app's own per-frame CPU cost
is 1.3 ms (p50) in the awui-look layout even while a 40 chunks/s stream re-runs the view 40
times a second (the earlier, plainer layout measured 0.31 ms).

Idle CPU is not zero because the demo deliberately keeps loops running (the 2.4 s liquid bar, the
1.8 s context ring, the 5 Hz overlay refresh). With F12 pressed and `--no-stream`, Rune still wakes
for those loops.

Memory is Rune's baseline, not this app's: 472 crates (wgpu, parley/skrifa, ICU4X, symphonia,
markdown, 80 highlighters) plus the two fonts. A release build with
`default-features = false` and no `tooling` would drop several MB and the audio/ICU families; that
trade was not measured here.

## Screenshots

`/workspace/plans/rust-port/run/shots-fix2/` (the awui-look pass; the earlier set is in
`/workspace/plans/rust-port/spikes/shots-rune/`):

| File | What |
|---|---|
| `rune-01-initial.png` | the first screen at 1280×800 with `--no-stream`: the whole shell, the seeded turn's table, code panel and diff, the composer |
| `rune-02-initial-top.png` | the same at 1280×1100, so the turn's own start is in view: the prompt bubble, the collapsed tool row, the heading |
| `rune-03/04/05-midstream-a\|b\|c.png` | three frames one second apart while the second answer streams: each block only grows, the typed line rides under it as plain text, nothing duplicates or glues |
| `rune-06-tool-expanded.png` | the transcript's tool row open (`--scene tool`): the three tool kinds and the diff under the spring disclosure |
| `rune-07-spike-panel.png` | the spike panel open (`F9`/`--scene spike`): tool card, liquid bar and ring, effort slider, approvals, shared element |
| `rune-08-reduced-motion.png` | `--reduced-motion`: the HUD says so, the loops settle at once |
| `rune-09-composer-focus.png` | scripted Tabs: a visible focus ring on a composer pill |
| `rune-10-scale2.png` | the same screen at `--scale 2`: 2560×1600, glyphs re-rasterised, the send arrow still crisp |
| `ref-00-start.png`, `ref-01-chat.png`, `ref-02-tool-open.png` | the REAL web UI on this branch (temp state, fake harness), the reference the restyle was compared against |

Every `--shot` still is 1280×800 at `--scale 1` unless its row says otherwise. Every PNG here is
under 500 KB without quantising.

## The animation table (plan v2 §8), with the verdicts measured here

Fidelity: exact = same curve and behaviour from an API knob; close = same look, re-expressed;
hard = must be hand-built. Effort: S / M / L.

| Effect | Rune verdict | Fidelity | Effort | Evidence in this crate |
|---|---|---|---|---|
| Spring token shapes | Pasting awui's sampled `linear()` stops is **exact** (`Easing::Piecewise` + `Curve::tween(0.38, …)`). As a physics spring, Rune's `duration` is the perceptual `2π/ω`, so `Spring::new(0.38, 0.28)` is 1.6× too slow; the fit for awui's shape is `Spring::new(TAU/28.95, 0.28)` | exact / close | S | `theme.rs`, 2 unit tests on the curve and the fitted spring |
| Collapse unfurl + timed unmount | Native: a growth-stack row's measured height on the spring plus presence for the unmount | close–exact | S | `02`/`03`, body rects 33 → 116 → 149 pt, cards below carried |
| Liquid `--filled` + loops | The fill springs on the token and loops; the CSS wave/meniscus/ring-swell keyframes are simplified to a meniscus cap and a plain arc | close | S–M | `05`, `Liquid progress` card |
| Effort slider sim + neck path | **Exact**: the sim ports 1:1 and the neck is the browser's own SVG path string, parsed by `rune::Path::from_svg` and filled by `El::shape` | exact | M | `effort.rs` (6 tests), `05` |
| Backdrop blur + 600 ms settle | Real `El::backdrop_blur(σ)` GPU pass; the gate is an app timer. No `saturate` on the pass | close | S | `01` (gated, `no blur` tag) vs `01b` (blur on) |
| Pane / width springs, dock | `El::motion(spring)` + `width_leads()`/layout springs; no panes in this demo | close | S | not exercised |
| Chevron rotate | Exact: a vector path rotated in radians on the spring (never a scaled glyph) | exact | S | `02` |
| Pulses, shimmer, fades | Exact: `LoopSpec::opacity` loops on the retained scene, `Transition` and eased fades | exact | S | inbox dots, message entrances |
| Exit / unmount | Exact: presence keeps the node mounted through its exit curve | exact | S | `10`, card 1 still mounted at y−2.7 pt while 2 and 3 glide up |
| Hero-grid canvas | `El::shape`/`Shape` + `Live` cover it; not built here | close | S | — |
| FLIP, queue-glide, popup morph | Matched geometry is one line and works (rect trace 659 → 697 pt while resizing). The popup is anchor + scale/opacity, not a box FLIP | close / partial | M | `04`, `09` |
| Ripple | Hand-drawn ink at the press point (no built-in) | close | S | send button, 450 ms |
| 120 Hz under a streaming chat | Not judgeable without a GPU. The app's own CPU per frame is p50 0.31 ms even with 40 commits/s (`--bench 30`); the windowed software-raster cost is in the measurements | ? | — | `--bench` |
| Reduced motion | Exact and built in: `Cx::reduced_motion` swaps travel/scale/blur for `REDUCED_FADE`, growth settles at once | exact | S | `06` |

Net: Rune wins or ties every row the plan listed, and the one row it "lost" (pasting easing stops
verbatim) it also does. The only shortfalls found are cosmetic (saturate, the CSS fluid keyframes)
plus the popup box FLIP; nothing structural. The plan's one open Rune question — whether a custom
vector path exists for the effort slider's neck — is answered **yes**.

