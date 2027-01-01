# Install and run

## Install

The packaged product is the native Rust server **awui-serve**: the web bundle, harness extensions, and orchestration skills are embedded, and the native terminal client `awui-tui` is staged beside it (and embedded when packaging builds it). Take the tarball, AppImage, or `.deb` from the [releases page](https://github.com/drishal/awui/releases), or build it from a checkout ([what that needs](#from-source)).

The Linux packages run on any distribution with **glibc 2.28 or later** (Debian 10, Ubuntu 20.04, Fedora, Arch, and newer; `ldd --version` prints yours). They need nothing else installed. Alpine and other musl systems build from source. On Windows x64, take the [installer](#windows). macOS and Linux on arm64 have no package ([building it there](#macos-and-linux-on-arm64-not-tested)).

`./setup.sh` in a checkout asks, builds with the pinned toolchain, links `~/.local/bin/awui` to the native server, and enables the user service. If `awui` is already on your PATH it stops and points you at `./setup.sh --update`, which asks before it starts whether to restart the service afterwards (defaulting to no when chats are live), so you can step away while it pulls, rebuilds, relinks, and restarts; it also rebuilds `awui-rune` and relinks `~/.local/bin/awui-rune` when the desktop client is installed. Add `--rune` to install the desktop client too (`./setup.sh --rune` on a machine that already has awui builds and links only `awui-rune`). Where devenv is installed it builds inside `devenv shell`; anywhere else, or with `--no-devenv`, it uses the tools on your PATH, and says what is missing or too old before it builds anything. Both build the release profile (the desktop client uses thin LTO by default); pass `--debug` to either mode to build the debug profile instead, or `--fast` to build `awui-rune` with the fast release-codegen profile (no cross-crate LTO, more codegen units, incremental). By hand:

```bash
git clone https://github.com/drishal/awui.git
cd awui
npm ci
npm run build:binary       # builds target/release/awui-serve, and packages it under dist/packages
./target/release/awui-serve       # web UI + API on http://127.0.0.1:4783
./target/release/awui-serve tui   # the native terminal client
./target/release/awui-serve install tui      # puts `atui` on PATH
./target/release/awui-serve install service  # systemd user unit (Linux)
./target/release/awui-serve doctor
./target/release/awui-serve setup      # which agents, the sidebar, the theme
./target/release/awui-serve setup mcp
```

`awui tern` draws awui in a [Tern](https://stencil.so/tern) pane. The binary carries that client, and it needs Bun, or Node 22.19 or later, on the PATH (see [terminal.md](terminal.md)). The Node server remains the reference implementation: `npm run dev` runs it with Vite, `npm run build && npm start` runs the built copy, and `npm run service -- install` installs it from a checkout. It never starts the native clients.

## Setting up

The first page awui opens asks which agents to use, how the sidebar lists chats, and the theme ([the first run](usage.md#the-first-run)). On a server, or anywhere a terminal is easier, `awui setup` asks the same and then offers to keep awui running in the background and to install the desktop app:

```console
$ awui setup
Which agents do you use?

  1 [x] Claude Code  2.1.5 · Signed in
  2 [x] Codex        Installed, not signed in: run `codex login`

Numbers to switch on or off, or Enter to go on:
```

It prints plain lines, so it works over SSH and in a serial console. Enter keeps the answer shown, nothing is saved before the last question, and running it again starts from what is saved. Over SSH it ends with the `ssh -L` command that opens awui on your own computer, and with `loginctl enable-linger`, which keeps the background service up after you log out.

A script answers with options instead:

```bash
awui setup --yes --agents claude,codex --sidebar inbox --theme dark --service
awui setup --json        # what it found and what would be saved; changes nothing
```

`--yes` keeps every answer no option names. Without a terminal and without `--yes` nothing is saved and the exit code is 1. If awui is already running, the answers go through it and take effect at once.

## From source

awui builds with a distribution's ordinary tools; Nix and devenv are a convenience, not a requirement.

| Needed | Version | For |
|---|---|---|
| git, curl, a C compiler | any | the build |
| Node and npm | 22.19 or later (24 LTS recommended) | the web page and the build scripts |
| Rust | 1.96 or later (Rust 1.96 is the oldest that builds every dependency) | the server and the native clients |
| Zig | 0.17 (no other series) | the terminal engine inside the native clients |
| pkg-config and ALSA's development files | any | only the desktop client (`awui-rune`), for dictation |

**Arch** has all of it in its own repositories:

```bash
sudo pacman -S --needed git curl base-devel nodejs npm rust zig
sudo pacman -S --needed alsa-lib          # only for the desktop client
```

**Debian 13 and Ubuntu 24.04** have an older Node and Rust and no Zig, so those come from their makers:

```bash
sudo apt install git curl xz-utils build-essential rustup
sudo apt install pkg-config libasound2-dev          # only for the desktop client
rustup default stable

# Node 24 and Zig 0.17.1 for x86_64, unpacked under /opt and linked onto the PATH.
node=$(curl -fsSL https://nodejs.org/dist/latest-v24.x/SHASUMS256.txt | grep -o 'node-v24[^ ]*linux-x64.tar.xz')
curl -fsSL "https://nodejs.org/dist/latest-v24.x/$node" | sudo tar xJ -C /opt
curl -fsSL https://ziglang.org/download/0.17.1/zig-x86_64-linux-0.17.1.tar.xz | sudo tar xJ -C /opt
sudo ln -s /opt/zig-x86_64-linux-0.17.1/zig /opt/"${node%.tar.xz}"/bin/{node,npm,npx} /usr/local/bin/
```

An older release without a `rustup` package takes Rust from [rustup.rs](https://rustup.rs) instead. Then, on either:

```bash
git clone https://github.com/drishal/awui.git
cd awui
./setup.sh            # add --rune for the desktop client
```

A package built this way (`npm run build:binary`) runs on that machine and on newer ones. `npm run build:release` builds the one that runs from glibc 2.28 on; it also needs [cargo-zigbuild](https://github.com/rust-cross/cargo-zigbuild), and refuses to package a binary that still points into `/nix/store` or asks for a newer glibc. `scripts/check-linux.sh` proves both in clean containers (see [Testing](testing.md#linux-distributions)).

The agents (`pi`, `omp`, `hermes`, `claude`, `codex`, `opencode`, `grok`, `dsh`) are installed and logged in separately. A missing one shows as unavailable instead of crashing the app. The reference web server is `npm run dev`, or `npm run build` then `npm start`. From a checkout the Tern client runs under Bun 1.3.14+ as `npm run tern`; its dependencies (`@stencil-hq/tern`, `solid-js`, `zod`) are the root lock's pinned versions, resolved from the root `node_modules` (the vendored package is not a separate install). The compiled native server carries `awui-tui`; the Rune desktop client (`crates/awui-rune`) is a separate package and `awui desktop` launches it.

### macOS and Linux on arm64 (not tested)

There is no package for macOS or for Linux on arm64: nobody working on awui has a machine to test one on. The code still has its macOS parts, so a build from source may well work. If you have such a machine, please try it and [open an issue](https://github.com/drishal/awui/issues) with what you find, including when everything works.

The quickest way is to give this prompt to a coding agent on that machine. It builds in a new folder, runs awui on another port with settings and state of its own, and asks before it installs or posts anything.

```text
Build awui from source on this computer, test it, and write me a report. awui is a local web UI for
coding agents: https://github.com/drishal/awui. macOS and Linux on arm64 are not tested by its
maintainers, so what works matters as much as what fails.

Rules
- Work in a new folder, ~/awui-port-test. Do not run setup.sh, `awui install`, or anything with sudo.
- Leave any awui already on this computer alone: its server on port 4783, ~/.config/awui and
  ~/.local/state/awui.
- If a tool is missing, tell me the command that installs it and wait for my yes.
- Do not send a prompt to a real model. The built-in "fake" agent is enough.
- Report only what you ran and saw. Mark what you could not check as "not checked".

1. Record the computer
   OS version, CPU (`uname -m`), and the versions of node, npm, rustc, zig and the C compiler.
   Needed: git, curl, a C compiler (macOS: `xcode-select --install`), Node 22.19 or later, Rust 1.96
   or later, and Zig 0.17 exactly (another series does not build). On Linux, the desktop client also
   needs pkg-config and ALSA's development files.

2. Build
   git clone https://github.com/drishal/awui.git ~/awui-port-test && cd ~/awui-port-test
   Check out the newest release tag, and note it and the commit.
   npm ci
   npm run build
   npm run build:binary              # server and terminal client, into target/release
   (cd crates/awui-rune && cargo build --profile fast)     # desktop client
   If Zig itself crashes (a signal, not a compile error) while building libghostty-vt, a package it
   needs could not be downloaded: run `node scripts/zig-packages.mjs` and the same command again.
   If one fails, keep the first error in full, then go on with whatever does not depend on it. You may
   try a small fix in this folder: keep it as a diff and say what it changes.

3. Run the tests
   cargo test --workspace --locked --no-fail-fast
   (cd crates/awui-rune && cargo test --locked --profile fast)
   npm test
   List every failure by name with its message. Run a failed test once more by itself, and say whether
   it failed again.

4. Start the server, kept apart from any other awui
   mkdir -p /tmp/awui-port/config /tmp/awui-port/state /tmp/awui-port/projects/demo
   git -C /tmp/awui-port/projects/demo init
   AWUI_CONFIG_DIR=/tmp/awui-port/config AWUI_STATE_DIR=/tmp/awui-port/state \
   WORKSPACE_ROOTS=/tmp/awui-port/projects AWUI_HARNESSES=fake AWUI_HERDR=0 PORT=4799 \
   ./target/release/awui-serve
   On macOS, if the program is "killed" at once, its signature is the likely cause: note it, run
   `codesign --force --sign - <file>` on it, and try again.
   Run `./target/release/awui-serve doctor` with the same variables and keep its output.

5. Check each part, with a screenshot where you can take one
   Web, at http://127.0.0.1:4799
   - Start a chat in the demo project and send "tool", then "edit", then "ask", and answer the question.
   - Send "slow and long" and stop it while it runs.
   - Open the terminal panel: type, resize it, run `ls`. Run `sleep 300`, close the panel, and check
     that no `sleep 300` is left running.
   - Reload the page: the chat is still there.
   Terminal client: ./target/release/awui-tui --url http://127.0.0.1:4799
   - Open the same chat, send "tool", scroll, and quit. The terminal must be left clean.
   Desktop client: AWUI_RUNE_STATE=/tmp/awui-port/rune \
     ./crates/awui-rune/target/fast/awui-rune --live http://127.0.0.1:4799
   - The window opens, text is sharp, and scrolling is smooth. Send "tool", open and close its card,
     open the terminal, copy and paste, and resize the window.
   - On macOS, check that the shortcuts use the Command key.

6. Clean up
   Stop the server you started, by its process id. Tell me which folders you made; delete them only if
   I say so.

7. Report, in Markdown
   - The computer and versions from step 1, and the awui tag and commit.
   - A table with one row each for: server build, desktop build, Rust tests, desktop tests, Node tests,
     web, web terminal, terminal client, desktop client. Each is works, broken or not checked, with one
     line of detail.
   - For each problem: the exact command, the first error, and how to make it happen again.
   - The diff of any fix you tried.
   Take out my user name, computer name, home folder path and any tokens. Show me the report first, and
   open an issue at https://github.com/drishal/awui/issues only if I say yes. Title it
   "Port report: <OS> <version> on <CPU>".
```

### Windows

Download `awui-<version>-windows-x64-setup.exe` from the [releases page](https://github.com/drishal/awui/releases) and open it. It needs no administrator and no other software, has one page, and opens awui when it is done; awui then asks [which agents you use and how it should look](usage.md#the-first-run). Nothing needs a terminal.

- **Windows protected your PC**: the installer is not signed with a certificate yet, so SmartScreen shows this. The SHA-256 beside the download tells you the file is the one released (`Get-FileHash` in PowerShell prints yours). **More info → Run anyway** goes on.
- **Start awui when I sign in to Windows** is off unless you tick it.
- **Command-line tools only, without the app**, under Advanced, is for a computer you reach another way. Open a new terminal afterwards: `awui` starts the server, and the web UI on `http://127.0.0.1:4783` asks the same questions. `awui setup` asks them in the terminal instead.

The app holds the whole of awui, the server and the web UI with it, and its window can be closed: awui stays in the tray until you quit it there, so agents go on working. Everything goes to `%LOCALAPPDATA%\Programs\awui`, and `awui` works in any new terminal. To update, run a newer installer: it asks before it closes an awui that is open, and keeps your answers. Uninstall it from Windows's own Settings → Apps. Your settings and chats stay either way.

The `.zip` beside it has the server and the terminal client alone, for running awui from a folder without installing it.

awui runs natively on Windows (x64): the server, the web UI, the desktop app (`awui-rune`), the terminal client (`awui-tui`), and every harness it drives (Pi, omp, Hermes, Claude Code, Codex, OpenCode, Grok Build, DeepSeek Harness, the Awui chat harness, and ACP agents). A Windows computer can also be [linked](computers.md) with a Linux one, in either direction.

**Building it** needs only the standard Windows tools, not Nix or devenv: [Git](https://git-scm.com/download/win), [Node](https://nodejs.org) 24 LTS, [Rust](https://rustup.rs) (the MSVC toolchain), the Visual Studio Build Tools with the "Desktop development with C++" workload, and [Zig](https://ziglang.org/download/) 0.17.1 on `PATH` (it builds the terminal client's terminal engine). Then, in a new shell:

```powershell
npm.cmd ci
npm.cmd run build:binary     # native package under dist\packages
npm.cmd run build:installer  # the installer beside it (adds the desktop app; needs Inno Setup 7)
```

Unpack the `.zip` it writes there and run `awui-serve.exe`; the web UI and API come up on `http://127.0.0.1:4783`. Two things to know while building:

- PowerShell's default execution policy refuses npm's `.ps1` shims, so call `npm.cmd` (and `pi.cmd`, `codex.cmd`, …) or allow local scripts with `Set-ExecutionPolicy -Scope CurrentUser RemoteSigned`. awui itself starts the `.cmd` shims and is not affected.
- If Zig's build runner crashes on the terminal engine, a package it needs could not be downloaded: run `node scripts/zig-packages.mjs` and build again.

**The harnesses** install with their own Windows installers and must be signed in there, as anywhere else. awui finds them on the `PATH` it was started with, so start it from a shell opened after installing them.

- npm 11 and later hold back packages' install scripts. OpenCode and DeepSeek Harness need theirs: `npm.cmd install -g --allow-scripts=@opencode/cli,@deepseek-ai/dsh-subprocess-local,koffi,node-pty,protobufjs @opencode/cli @deepseek-ai/dsh`.
- Claude Code's installer puts `claude.exe` in `%USERPROFILE%\.local\bin` and does not add that folder to `PATH`: add it yourself.
- `awui-serve doctor` says which harnesses awui can see.

Differences from a POSIX host:

- Settings default to `%APPDATA%\awui` and state to `%LOCALAPPDATA%\awui` (an explicit `XDG_CONFIG_HOME`/`XDG_STATE_HOME` still wins).
- Windows has no SIGTERM, so a stopping harness is ended with its whole process tree at once.
- The terminal opens the shell `%ComSpec%` names, which is `cmd.exe` unless you change it.
- `awui install service`, `install tui`, `install desktop` and `update` are for Linux. Here the installer brings the app and the terminal client (`awui tui`), and a newer installer is the update.
- herdr and Codex's shared socket are POSIX only.

Open http://127.0.0.1:4783/ on this machine. No token and no sign-in: local use is open.

Settings live in `~/.config/awui/`: `config.yml` (start from [`config.example.yml`](../config.example.yml)) and, optionally, a base16 `theme.yml`. To use it from other devices (LAN and/or Tailscale Serve), set:

```yaml
host: 0.0.0.0          # prints LAN: http://<ip>:4783/ for each address
auth:
  username: you
  password: your-password
```

then restart. Other devices get a sign-in form; this machine still opens directly. If you would rather not keep the password in a file, leave it out and run `npm run set-password` instead (it stores only a scrypt hash).

| Script | What it does |
|---|---|
| `npm run dev` | Backend under `tsx watch` plus Vite on :5173, proxying `/api`. Prints a `Dev UI: http://127.0.0.1:5173/` link. |
| `npm run set-password` | Alternative to `auth.password`: sets the login for other devices, storing a salted scrypt hash only. Changing it signs every device out. |
| `npm run typecheck` | Strict TypeScript for server, web, and tests (three projects) |
| `npm test` | Vitest integration plus scripts; `tests/smoke` opts itself out unless `SMOKE=1`. No model tokens by default. |
| `npm run test:tern` | Build first, then the Tern client's tests under Bun with Solid's reactive build (`--conditions=browser`) |
| `npm run test:e2e` | Builds, then runs Playwright (Chromium) against the fake harnesses (roughly 12 min, depends on host load) |
| `npm run test:e2e:fast` | The same suite in parallel shards (one per four cores, `AWUI_E2E_SHARDS` to choose) with distinct ports, state folders and output dirs (about 6 min on a 36-thread box) |
| `npm run smoke` | Opt-in checks against the real installed Pi, omp, Hermes, Claude Code, Grok Build, and DeepSeek Harness (see [Testing](testing.md)) |
| `npm run build` / `npm start` | Build and run the reference Node web UI + API from source |
| `npm run build:binary` | Build and package the native `awui-serve` and `awui-tui` under `dist/packages`, with the tools listed under [From source](#from-source) |
| `npm run build:release` | The same for a release: a Linux package that runs on glibc 2.28 and later (needs cargo-zigbuild) |
| `npm run build:installer` | Windows: the installer, `awui-<version>-windows-x64-setup.exe` and its `.sha256`, from the programs `build:binary` wrote and the desktop app it builds |
| `npm run build:release:desktop` | The desktop client as `awui install desktop` downloads it: `awui-rune-<version>-<triple>.zst` and its `.sha256`, for glibc 2.28 and later. Upload both to the release tagged `v<version>` |
| `scripts/check-linux.sh` | Builds from source on plain Arch or Debian, or starts a package on six distributions, in containers |
| `npm run tern` | The Tern client from a checkout, under Bun with `--conditions=browser` |

## Updating

```bash
awui update            # the latest release (Linux)
awui update edge       # the latest commit that passed every check, already built
awui update 0.1.0      # one release by its number, also to go back; 0.1.0 is the first it can install
./setup.sh --update    # in a checkout: the newest commit, built here
```

Each takes over from the others. An `edge` build is there about half an hour after its commit, and needs no checkout and no compiler; only the newest one is kept. `awui update` replaces the `awui` in `~/.local/bin`, whether `install service` copied it there or `setup.sh` linked it, with `awui-tui` and, when it is there, `awui-rune`, so all of them come from the same release. `./setup.sh --update` links them to the checkout's build again. Settings and chats are the same files either way. An older awui may not know a setting that a newer one saved.

It downloads the release's own files, checks them against the SHA-256 published beside them, and starts each once with `--version` before it replaces anything, so a download that is damaged or cannot run here changes nothing. When the user service is running, it asks before the download whether to restart it, and says how many chats are live. Without a terminal to ask on, it restarts the service only if no chat is live. Test releases (`0.2.0-rc.1`) are installed only when you name them. A launcher script of your own at `~/.local/bin/awui-rune` is left alone.

It needs `curl` and `tar`. A `.deb`, an AppImage or a package you unpacked somewhere else is updated by taking the new one.

## Desktop client (optional)

The desktop client is **awui-rune**, a native Rust client in `crates/awui-rune` (its own cargo workspace). It is a client of the same server as the browser, drawn natively. The native `awui-serve`'s `awui desktop` launches it when `awui-rune` sits beside the server, is on `PATH` or in `~/.local/bin`, or is named by `AWUI_RUNE_BIN`.

```bash
awui install desktop    # Linux x64: downloads awui-rune for this awui's version into ~/.local/bin
awui desktop            # launches it
awui uninstall desktop  # removes it again; its settings stay
```

It is a download of its own, about 50 MB, because a computer that only serves awui does not need it. Nothing fetches it unless you run that command. The installer takes the client from the GitHub release with awui's own version, checks it against the SHA-256 published beside it, starts it once with `--version`, and only then puts it in place, so a client that cannot run here (one without ALSA's `libasound.so.2`, say) never replaces one that can. `awui update` brings it along with awui. It needs `curl`. `AWUI_RELEASES_URL` names a mirror laid out like GitHub's `releases/download`, or a local folder as `file:///path`; `awui update` reads which releases there are from its `releases.json`, GitHub's own list saved as a file. A client you set up yourself, a link into a checkout (`./setup.sh --rune`) or a launcher script, is left alone by `install desktop` and `uninstall desktop`.

The web UI needs no such step: it is inside `awui-serve`, and neither it nor the server uses Node.

There is no Electron shell and no `apps/desktop`; those retired with the native client. A running server writes its port into `$XDG_STATE_HOME/awui/server.json` (with its pid), so a client with the state folder but not the port can find it.

## Developer environment

`devenv` gives the pinned toolchain (Node 22, Rust, Bun for the Tern client, the e2e browsers): `devenv shell` enters it, `devenv up` runs `npm run dev` as a process. `npm run build:binary` builds and packages the native server and terminal client; a package built inside the shell is linked against Nix's own libraries, so its file name ends in `-nix-only` and it starts only on this machine; `npm run build:release` makes one for every Linux. Without `devenv`, install what [From source](#from-source) lists, plus Bun 1.3.14+ for the Tern client from a checkout (the native `awui-tui` does not need it). The doctor check flags a missing harness, not a missing Bun.

## Autostart (systemd user service)

For the native package, run `awui-serve install service` (Linux). The section below is the reference Node checkout's own service.

[`contrib/systemd/awui.service`](../contrib/systemd/awui.service) runs the checkout's build as a systemd user service. Build first, then install it:

```bash
npm ci && npm run build
npm run service -- install      # writes ~/.config/systemd/user/awui.service, enables and starts it
npm run service -- print        # show the unit without installing
npm run service -- uninstall    # stop, disable, remove
```

The installed unit holds this checkout's path, the `node` that ran the install, and your shell's `PATH`, so `pi`, `omp`, `hermes`, `claude`, and the agents' own tools are found as in a terminal; after moving either, install again. It sets no app settings, so port, host, and the login come from `~/.config/awui/config.yml`. It is skipped (not restart-looped) until `dist/` is built, a stray kill brings it back (`Restart=always`), and bad settings (such as `HOST=0.0.0.0` without a login) stop it with exit code 78 and the reason in the journal instead of restarting it every 5 seconds. Under systemd the Settings dialog can restart the server. To keep it running while you are logged out: `loginctl enable-linger "$USER"`.

```bash
systemctl --user status awui
journalctl --user -u awui -n 20     # shows the Local:/LAN:/Serve: addresses
git pull && npm ci && npm run build && systemctl --user restart awui   # update
```

**home-manager:** [`contrib/home-manager/awui-service.nix`](../contrib/home-manager/awui-service.nix) declares the same unit (absolute `${pkgs.nodejs}`, no secrets); add it next to the theme module and rebuild. `npm run service` leaves a unit that home-manager manages alone.

**Coming from agent-web-ui** (the old name): the state folder moves itself to `$XDG_STATE_HOME/awui` and the settings folder to `~/.config/awui/` on the first start, so the sign-in, devices, pins, checkpoints, config.yml, and theme.yml carry over. `npm run service -- install` replaces the old `agent-web-ui` unit it installed with `awui`. A home-manager setup renames `systemd.user.services.agent-web-ui` to `awui` itself (stop the old unit first, or both will want the port).

`npm start` keeps working either way.

## The modules and a package under another name

Both modules start whatever `getExe package` finds, and the home-manager one
runs a checkout's Node entry point. A package whose executable is named
differently — the Rust server's `awui-serve` — needs no change to its insides:
give the package `meta.mainProgram = "awui-serve"`, or name the binary with
`services.awui.command`. The home-manager module takes the same option to
start a single binary instead of Node.

## Secrets on NixOS and home-manager

Neither Nix module takes a key as a Nix value. A rendered `config.yml` lands in
`/nix/store`, where every local user can read it, so a key in `extraConfig` is
published. Both modules instead take `environmentFiles`: paths that systemd
reads into the unit's environment when it starts (`EnvironmentFile=`), one
`KEY=VALUE` line each. The file is read where it lives, so name a runtime path —
an agenix or sops-nix secret's `.path`, or a file you place yourself. A Nix path
(`./secret.env`) would be copied into the store and is not a string, so the
option refuses it, and a store path is refused by an assertion. The unit warns
by name when `extraConfig` holds a key that looks like a credential (a name with
`api_key`, `token`, `secret`, or `password`).

```nix
# agenix: one file of KEY=VALUE lines, decrypted at boot.
age.secrets.awui-env = { file = ./secrets/awui-env.age; };   # root-owned by default
services.awui.environmentFiles = [ config.age.secrets.awui-env.path ];

# sops-nix: a template renders the same file from your sops secrets.
sops.secrets.TYPESAFE_API_KEY = { };
sops.secrets.CMD_API_KEY = { };
sops.templates."awui.env" = {
  content = ''
    TYPESAFE_API_KEY=${config.sops.placeholder.TYPESAFE_API_KEY}
    CMD_API_KEY=${config.sops.placeholder.CMD_API_KEY}
  '';
};
services.awui.environmentFiles = [ config.sops.templates."awui.env".path ];
```

The NixOS unit reads the files as root before it drops privileges, so they may be
root-only; the home-manager unit runs as you, so you must be able to read them.
The variables awui itself reads are `TYPESAFE_API_KEY` and `CMD_API_KEY` (the
optional tool-card normalizer's keys; each wins over `config.yml`), plus
`AUTH_USERNAME` and `AUTH_PASSWORD` (the login for other devices, when
`config.yml` holds none; the pair is required together).
The normalizer's `cloudflare_api_token` (Workers AI) and `api_key` (an
OpenAI-compatible API) have no environment alternative: leave `extraConfig` empty and keep that one key in a hand-written
`~/.config/awui/config.yml` (mode 0600) if you use that source, or pick another.

Under home-manager the option is the same one (`services.awui.environmentFiles`,
the user unit's `Service.EnvironmentFile`). This module declares a systemd unit
only: on darwin nothing starts awui, and launchd has no environment file, so run
the server from a shell that exports the variables, or point a `launchd.user.agents`
entry at a wrapper script that does.
