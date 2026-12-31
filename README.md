# awui

awui is a local, private web UI for the coding agents you already use: **Pi**, **omp**, **Hermes**, **Claude Code**, **Codex**, **OpenCode**, **Grok Build**, and **DeepSeek Harness** — plus any other [ACP](https://agentclientprotocol.com) agent (Gemini CLI, Qwen Code, Goose, Cline, …) from a few lines in `config.yml`.

Each agent keeps its own models, logins, settings, tools, and session files. awui gives it one window — on your desktop, on your phone over Tailscale, or in a terminal with the native `awui-tui` (also installed as `atui`) and `awui tern` — and adds what a terminal does not have: tabs, checkpoints, search across chats, review comments, usage, and notifications.

[![A one-minute tour of awui](docs/awui-poster.jpg)](docs/awui.mp4)

▶ [Watch the one-minute tour](docs/awui.mp4) (1080p, with sound).

## Install

### From a release (beta)

Download the native `awui-serve` package for your platform from the [releases page](https://github.com/drishal/awui/releases): the tarball, the AppImage, or the `.deb` (Linux with glibc 2.28 or later: Debian 10, Ubuntu 20.04, Fedora, Arch, and newer), or the Windows `.zip`. Both are x64 only. macOS and Linux on arm64 are not tested and have no package; [you can help by building it there](docs/install.md#macos-and-linux-on-arm64-not-tested). The native `awui-tui` terminal client is staged beside the server and embedded in the packaged binary; the `awui-rune` desktop client is a separate package. No Node or Bun is needed for either.

```bash
tar xzf awui-serve-<version>-<triple>.tar.gz
./awui-serve            # web UI + API on http://127.0.0.1:4783
./awui-serve tui        # the native terminal client
```

Open http://127.0.0.1:4783. Windows builds are unsigned, so the system will ask you to allow them; checksums are on the release page.

### From source

You need git, curl, a C compiler, Node 22.19 or later with npm, Rust 1.96 or later, and Zig 0.17. Nix is not needed. On Arch that is one line:

```bash
sudo pacman -S --needed git curl base-devel nodejs npm rust zig
```

Debian and Ubuntu are a few lines more: see [the install guide](docs/install.md#from-source). Then:

```bash
git clone https://github.com/drishal/awui.git
cd awui
./setup.sh                # builds awui, links ~/.local/bin/awui, and starts it as a user service
```

It names anything that is missing before it builds. To build by hand, run `npm ci && npm run build:binary`, then `./target/release/awui-serve`; the package is under `dist/packages`. To work on awui, `npm run dev` runs the Node reference server and Vite on http://127.0.0.1:5173.

The agent CLIs you use are installed and logged in separately; a missing one shows as unavailable instead of breaking the app.

### Updating

`awui update` installs the latest release, `awui update edge` the latest commit that passed its checks, and `./setup.sh --update` builds a checkout's newest commit. On Linux you can go from any of them to another: see [the install guide](docs/install.md#updating).

### Desktop client (optional)

The desktop client is **awui-rune**, a native Rust client in `crates/awui-rune`; it is a client of the same server. `awui install desktop` downloads it on Linux, and `./setup.sh --rune` builds it from a checkout. The packaged `awui-serve`'s `awui desktop` launches it. Electron and `apps/desktop` have retired.

## First chat

1. Pick an agent and a project folder.
2. Type, or paste a screenshot.
3. Steer it, queue a follow-up, or stop it while it works.
4. Close the browser if you like — the run keeps going on the server.
5. Comment on any line the agent changed, and send the open comments back to it — or to another chat — as one prompt.

## Docs

| | |
|---|---|
| [Install, native clients, service, Windows](docs/install.md) | the long install guide and autostart |
| [Configuration](docs/configuration.md) | `config.yml`, environment, herdr |
| [Using awui](docs/usage.md) | the interface, turn by turn |
| [Headless CLI](docs/usage.md#the-headless-cli) | `awui run`, `send`, `wait`, `chats` from a script |
| [In a terminal](docs/terminal.md) | `awui-tui` (atui) and `awui tern` |
| [Harnesses](docs/harnesses.md) | adding or fixing a harness |
| [Agents delegating to agents](docs/orchestration.md) | the orchestration tools, their limits, and the council/advisor/handoff skills |
| [Architecture](docs/architecture.md) | how each agent is driven, adapters, approvals |
| [Security](docs/security.md) | LAN, Tailscale, the threat model |
| [Linked computers](docs/computers.md) | one awui linked to another's over TLS: sessions, agents, files, terminals, pairing, a NixOS module |
| [Theme](docs/theme.md) | colours, base16, stylix |
| [Testing](docs/testing.md) | unit, e2e, smoke |
| [Credits](docs/credits.md) | design credits, what is not included |
| [UI map](docs/ui.md) | which component draws what |
| [Screenshots](docs/screenshots) | every screen |

## License

MIT.
