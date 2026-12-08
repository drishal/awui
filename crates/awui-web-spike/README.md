# awui-web-spike — S1 browser fixture

A copy of `crates/awui-rune`'s sidebar, transcript, composer, theme, icons and
motion, compiled as a `cdylib` for `wasm32-unknown-unknown`. The original native
crate is not modified. This crate is excluded from the root workspace.

It renders the synthetic `showcase` scene with its process details open. This
proves that awui's existing Rune views can render in a browser. It is not a
live awui client or a complete Tier 1 UI.

## Scope

- Included: the `awui-chat` view model and snapshot fold, fixture turns,
  Markdown, tool details, composer input, fixture app state, and Rune's real
  WebGPU/WebGL2 backends. The application supplies Inter and JetBrains Mono.
- Excluded from wasm: `awui-client`, `ureq`, sockets, threads, filesystem
  scenes, process arguments, native CLI tooling and server theme loading.
- Request/config/session buttons cannot contact a server. Approvals and
  preference changes only affect fixture state. Starting or changing chats is
  intentionally not implemented. The native tab strip and frame HUD are omitted
  because they need server state and native measured timings respectively.
- Measurements and the S1 verdict are in `../../parity/spike-rune-web.md`.

`deps/` contains protocol-source copies so the fixture does not modify or
silently depend on temporary `/tmp` paths. Refresh them after a protocol change;
do not edit them to add production functionality. The target-independent
`Answer` enum is separate from the native session module.

## Build

The pinned checkout selected Rune revision
`9e142df3d93a4c37df15a0b42393498d928f0f01`. Its own example needs
wasm-bindgen-cli 0.2.129; the current awui dependency graph selects 0.2.130.
`scripts/web-build.sh` requires the bindgen CLI version in the application's
lockfile, not just any current version.

Use a toolchain with the wasm32 standard library and a local bindgen installation.
The reproducible Nix commands, `/tmp` bindgen root, build wrapper and browser
launcher are recorded in the parity report. All wasm builds use the repository's
ignored `target-web/` directory.

```sh
# Required production-shape check: native networking is absent.
cargo check --target wasm32-unknown-unknown --lib --no-default-features

# Rune's copied script; run from crates/awui-web-spike with the bindgen path set.
scripts/web-build.sh awui-web-spike --out target/web-awui
```

Feature `web` selects `rune/webgl`, leaving WebGPU as preferred and WebGL2 as
fallback. The minimal default disables Rune defaults and uses no media/fonts
feature. `full` is a size-comparison feature that restores Rune's embedded
fonts, media decoders, image codecs, spellchecker and native tooling;
`native-theme` enables the native protocol theme adapter for compile auditing.
Neither enables live client behavior.

```sh
# Audit the target-gated protocol copy with its native feature enabled too.
cargo check --target wasm32-unknown-unknown --lib --features web,native-theme

# After refreshing protocol copies, regenerate the standalone lockfile.
python3 scripts/port-web.py
cargo generate-lockfile
cargo update --offline
```
