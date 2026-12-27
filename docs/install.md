# Install and run

## Install

The packaged product is the native Rust server **awui-serve**: the web bundle, harness extensions, and orchestration skills are embedded, and the native terminal client `awui-tui` is staged beside it (and embedded when packaging builds it). Take the tarball, AppImage, or `.deb` from the [releases page](https://github.com/drishal/awui/releases), or build it from a checkout.

`./setup.sh` in a checkout asks, builds with the pinned toolchain, links `~/.local/bin/awui` to the native server, and enables the user service. If `awui` is already on your PATH it stops and points you at `./setup.sh --update`, which asks before it starts whether to restart the service afterwards (defaulting to no when chats are live), so you can step away while it pulls, rebuilds, relinks, and restarts; it also rebuilds `awui-rune` and relinks `~/.local/bin/awui-rune` when the desktop client is installed. Add `--rune` to install the desktop client too (`./setup.sh --rune` on a machine that already has awui builds and links only `awui-rune`; outside devenv it needs Zig). Both build the release profile (the desktop client uses thin LTO by default); pass `--debug` to either mode to build the debug profile instead, or `--fast` to build `awui-rune` with the fast release-codegen profile (no cross-crate LTO, more codegen units, incremental). By hand:

```bash
git clone https://github.com/drishal/awui.git
cd awui
npm ci
npm run build:binary       # native awui-serve + awui-tui package under dist/packages
tar xzf dist/packages/awui-serve-*.tar.gz -C /tmp/awui
/tmp/awui/awui-serve       # web UI + API on http://127.0.0.1:4783
/tmp/awui/awui-serve tui   # the native terminal client
./target/release/awui-serve install tui      # puts `atui` on PATH
./target/release/awui-serve install service  # systemd user unit (Linux)
./target/release/awui-serve doctor
./target/release/awui-serve setup mcp
```

`awui tern` draws awui in a [Tern](https://stencil.so/tern) pane. The binary carries that client, and it needs Bun, or Node 22.19 or later, on the PATH (see [terminal.md](terminal.md)). The Node server remains the reference implementation: `npm run dev` runs it with Vite, `npm run build && npm start` runs the built copy, and `npm run service -- install` installs it from a checkout. It never starts the native clients.

## From source

Requirements: Node ≥ 22.19 (24 LTS recommended), npm, a Rust toolchain (inside `devenv shell` on NixOS), and `pi`, `omp`, `hermes`, `claude`, `codex`, `opencode`, `grok`, and/or `dsh` installed and logged in. A missing harness shows as unavailable instead of crashing the app. The native build is the flow above; the reference web server is `npm run dev`, or `npm run build` then `npm start`. From a checkout the Tern client runs under Bun 1.3.14+ as `npm run tern`; its dependencies (`@stencil-hq/tern`, `solid-js`, `zod`) are the root lock's pinned versions, resolved from the root `node_modules` (the vendored package is not a separate install). The compiled native server carries `awui-tui`; the Rune desktop client (`crates/awui-rune`) is a separate package and `awui desktop` launches it.

### Windows

awui runs natively on Windows (x64): the server, the web UI, the terminal client (`awui-tui`), and every harness it drives (Pi, omp, Hermes, Claude Code, Codex, OpenCode, Grok Build, DeepSeek Harness, the Awui chat harness, and ACP agents). A Windows computer can also be [linked](computers.md) with a Linux one, in either direction.

**Building it** needs only the standard Windows tools, not Nix or devenv: [Git](https://git-scm.com/download/win), [Node](https://nodejs.org) 24 LTS, [Rust](https://rustup.rs) (the MSVC toolchain), the Visual Studio Build Tools with the "Desktop development with C++" workload, and [Zig](https://ziglang.org/download/) 0.17.1 on `PATH` (it builds the terminal client's terminal engine). Then, in a new shell:

```powershell
npm.cmd ci
npm.cmd run build:binary     # native package under dist\packages
```

Unpack the `.zip` it writes there and run `awui-serve.exe`; the web UI and API come up on `http://127.0.0.1:4783`. Two things to know while building:

- PowerShell's default execution policy refuses npm's `.ps1` shims, so call `npm.cmd` (and `pi.cmd`, `codex.cmd`, …) or allow local scripts with `Set-ExecutionPolicy -Scope CurrentUser RemoteSigned`. awui itself starts the `.cmd` shims and is not affected.
- If Zig's build runner crashes on the terminal engine, run the build again: the crash is Zig's own and does not repeat every time.

**The harnesses** install with their own Windows installers and must be signed in there, as anywhere else. awui finds them on the `PATH` it was started with, so start it from a shell opened after installing them.

- npm 11 and later hold back packages' install scripts. OpenCode and DeepSeek Harness need theirs: `npm.cmd install -g --allow-scripts=@opencode/cli,@deepseek-ai/dsh-subprocess-local,koffi,node-pty,protobufjs @opencode/cli @deepseek-ai/dsh`.
- Claude Code's installer puts `claude.exe` in `%USERPROFILE%\.local\bin` and does not add that folder to `PATH`: add it yourself.
- `awui-serve doctor` says which harnesses awui can see.

Differences from a POSIX host:

- Settings default to `%APPDATA%\awui` and state to `%LOCALAPPDATA%\awui` (an explicit `XDG_CONFIG_HOME`/`XDG_STATE_HOME` still wins).
- Windows has no SIGTERM, so a stopping harness is ended with its whole process tree at once.
- The terminal opens the shell `%ComSpec%` names, which is `cmd.exe` unless you change it.
- `awui-serve install service` and `install tui` are not available yet. Start `awui-serve` from a shell or a Scheduled Task, and run the terminal client as `awui-serve tui`.
- herdr and Codex's shared socket are POSIX only, and the desktop client (`awui-rune`) has not been built on Windows yet.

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
| `npm run build:binary` | Build and package the native `awui-serve` and `awui-tui` under `dist/packages` (run inside devenv shell) |
| `npm run tern` | The Tern client from a checkout, under Bun with `--conditions=browser` |

## Desktop client (optional)

The desktop client is **awui-rune**, a native Rust client in `crates/awui-rune` (its own cargo workspace). It loads the page the server serves, so there is no second UI, and it is a client like the browser. The native `awui-serve`'s `awui desktop` launches it when `awui-rune` sits beside the server, is on `PATH`, or is named by `AWUI_RUNE_BIN`.

```bash
awui desktop          # from the native package: launches awui-rune
awui desktop --help   # what it will launch, without launching
```

There is no Electron shell, no `apps/desktop`, and no `awui install desktop`; those retired with the native client. A running server writes its port into `$XDG_STATE_HOME/awui/server.json` (with its pid), so a client with the state folder but not the port can find it.

## Developer environment

`devenv` gives the pinned toolchain (Node 22, Rust, Bun for the Tern client, the e2e browsers): `devenv shell` enters it, `devenv up` runs `npm run dev` as a process. `npm run build:binary` builds and packages the native server and terminal client; run it inside the shell so cargo and the system libraries match. Without `devenv`, install Node 22.19+, a Rust toolchain, and Bun 1.3.14+ (the Tern client needs Bun; the native `awui-tui` does not). The doctor check flags a missing harness, not a missing Bun.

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
The normalizer's `cloudflare_api_token` (Workers AI) has no environment
alternative: leave `extraConfig` empty and keep that one key in a hand-written
`~/.config/awui/config.yml` (mode 0600) if you use that backend, or pick another
normalizer backend.

Under home-manager the option is the same one (`services.awui.environmentFiles`,
the user unit's `Service.EnvironmentFile`). This module declares a systemd unit
only: on darwin nothing starts awui, and launchd has no environment file, so run
the server from a shell that exports the variables, or point a `launchd.user.agents`
entry at a wrapper script that does.
