# awui

awui is a local, private web UI for the coding agents you already use: **Pi**, **omp**, **Hermes**, **Claude Code**, **Codex**, **OpenCode**, **Grok Build**, and **DeepSeek Harness** — plus any other [ACP](https://agentclientprotocol.com) agent (Gemini CLI, Qwen Code, Goose, Cline, …) from a few lines in `config.yml`.

Each agent keeps its own models, logins, settings, tools, and session files. awui gives it one window — on your desktop, on your phone over Tailscale, or in a terminal with the native `awui-tui` (also installed as `atui`) and `awui tern` — and adds what a terminal does not have: tabs, checkpoints, search across chats, review comments, usage, and notifications.

[![A one-minute tour of awui](docs/awui-poster.jpg)](docs/awui.mp4)

▶ [Watch the one-minute tour](docs/awui.mp4) (1080p, with sound).

## Install

### From a release (beta)

Download the native `awui-serve` package for your platform from the [releases page](https://github.com/drishal/awui/releases): the tarball (any Linux or macOS), the `.zip` (Windows), the AppImage, or the `.deb`. The native `awui-tui` terminal client is staged beside the server and embedded in the packaged binary; the `awui-rune` desktop client is a separate package. No Node or Bun is needed for either.

```bash
tar xzf awui-serve-<version>-<triple>.tar.gz
./awui-serve            # web UI + API on http://127.0.0.1:4783
./awui-serve tui        # the native terminal client
```

Open http://127.0.0.1:4783. macOS and Windows builds are unsigned, so the system will ask you to allow them; checksums are on the release page.

### From source

You need Node 22.19+ and npm for the reference web server, and a Rust toolchain (inside `devenv shell` on NixOS) plus Bun 1.3.14+ for the Tern client and packaging. `npm run build:binary` builds the native `awui-serve` and packages it under `dist/packages`.

```bash
git clone https://github.com/drishal/awui.git
cd awui
npm ci
npm run build:binary      # native awui-serve + awui-tui package (dist/packages)
npm run dev               # legacy Node reference server + Vite on http://127.0.0.1:5173
# or run the native package:
./target/release/awui-serve
```

`npm run build` then `npm start` serves the reference web UI from `dist/` without the Vite dev server. The native package is the product; the Node server is the parity reference.

The agent CLIs you use are installed and logged in separately; a missing one shows as unavailable instead of breaking the app.

### Desktop client (optional)

The desktop client is **awui-rune**, a native Rust client in `crates/awui-rune`; it loads the page the server serves, so there is no second UI. The packaged `awui-serve`'s `awui desktop` launches it when `awui-rune` is beside the server or on `PATH`. Electron and `apps/desktop` have retired.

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
