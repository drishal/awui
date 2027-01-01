<h1 align="center">awui</h1>

<p align="center">A private, local interface for the coding agents you already use.</p>

<p align="center">
  <a href="https://github.com/drishal/awui/releases"><strong>Download</strong></a> ·
  <a href="docs/install.md">Install guide</a> ·
  <a href="docs/usage.md">User guide</a> ·
  <a href="docs/screenshots">Screenshots</a> ·
  <a href="docs/awui.mp4">One-minute tour</a>
</p>

[![A chat in awui: the prompt, the agent's steps folded into a list, and its answer](docs/screenshots/turn.png)](docs/screenshots)

awui runs the coding agents installed on your computer and keeps their chats in one place. Start a task at your desk, check on it from your phone, and review the changes when it is done. Use awui in a browser or terminal, or install the desktop app on Linux.

Your agents stay as they are. Each one keeps its own login, models, settings and session files, and awui never edits an existing session file.

## Features

- **Chats:** tabs, split views and search across your chats. Ask a side question with `/btw` without interrupting the main conversation. Agents keep working after you close the browser.
- **Review:** read each change as a diff, comment on lines, and send your comments back as one prompt. In Git repositories, you can restore files to their state before a prompt.
- **Agent collaboration:** continue a conversation with another agent, or let agents assign tasks to each other.
- **Other devices:** use awui on your phone over Tailscale, or [link computers](docs/computers.md) and work with their chats, files and terminals from one place.
- **Status:** see what is running, what needs your answer and how many tokens you have used. Turn on notifications to hear when an agent finishes or needs you.
- **Scripts:** start and follow chats from the shell with the [headless CLI](docs/usage.md#the-headless-cli).

## Supported agents

awui has built-in support for Claude Code, Codex, OpenCode, Pi, omp (oh-my-pi), Hermes, Grok Build and DeepSeek Harness. Available features vary by agent.

Other agents that speak the [Agent Client Protocol](https://agentclientprotocol.com), such as Gemini CLI, Qwen Code, Goose and Cline, can be added under **Settings → ACP agents** or in the [configuration file](docs/harnesses.md#any-acp-agent-from-config).

Install and sign in to each agent separately. awui shows the ones it cannot find as unavailable.

## Install

| Platform | Package |
|---|---|
| Linux x64 with glibc 2.28 or later (Debian 10, Ubuntu 20.04, Fedora, Arch and newer) | tarball, AppImage or `.deb` |
| Windows x64 | installer (`-setup.exe`) or `.zip` (both unsigned, so Windows asks before running them) |
| macOS, Linux on arm64 | no package yet; [try a build from source](docs/install.md#macos-and-linux-on-arm64-not-tested) |

Download a package from the [releases page](https://github.com/drishal/awui/releases). It includes the server, the web UI and the terminal client, and needs neither Node nor Bun. With the Linux tarball:

```bash
tar xzf awui-serve-*-linux-gnu.tar.gz
./awui-serve
```

Then open http://127.0.0.1:4783. The first time, awui shows which agents it found and asks which to use; then pick a project folder and send your first prompt. On a server with no browser, run `./awui-serve setup` to answer the same questions in the terminal.

On Windows, run the installer. It adds the desktop app to the Start menu and opens it, with no terminal needed.

On Linux, you can also run the commands below. Stop the running server with Ctrl+C before you install the service.

```bash
./awui-serve install service    # start awui when you log in, and add the `awui` command
./awui-serve install desktop    # download the desktop app (about 50 MB)
./awui-serve tui                # open the terminal client (awui must be running)
./awui-serve doctor             # check your setup and agents
```

The install guide covers [Windows](docs/install.md#windows), [autostart](docs/install.md#autostart-systemd-user-service) and the [desktop app](docs/install.md#desktop-client-optional) in detail.

### Update

On Linux, `awui update` installs the latest release and `awui update edge` installs the newest commit that passed every check. In a checkout, run `./setup.sh --update`. [More about updating](docs/install.md#updating).

### Build from source

You need Git, curl, a C compiler, Node.js 22.19 or later with npm, Rust 1.96 or later, and Zig 0.17. On Arch:

```bash
sudo pacman -S --needed git curl base-devel nodejs npm rust zig
git clone https://github.com/drishal/awui.git
cd awui
./setup.sh
```

The script checks for missing tools, builds awui and starts it as a user service. See the install guide for [Debian and Ubuntu](docs/install.md#from-source).

## Privacy and security

By default, awui accepts connections only from your computer. Anyone using that computer can open awui without signing in. Other devices must sign in. Your agents manage their own credentials and connect to their usual model providers.

Before you open awui to your network, read the [security guide](docs/security.md). It also explains how to connect a phone through [Tailscale](docs/security.md#tailscale).

## Documentation

**Using awui:** [Install](docs/install.md) · [User guide](docs/usage.md) · [Configuration](docs/configuration.md) · [Terminal clients](docs/terminal.md) · [Linked computers](docs/computers.md) · [Themes](docs/theme.md) · [Security](docs/security.md)

**Working on awui:** [Architecture](docs/architecture.md) · [Adding an agent](docs/harnesses.md) · [Agents delegating to agents](docs/orchestration.md) · [Web UI map](docs/ui.md) · [Design language](DESIGN.md) · [Testing](docs/testing.md)

## Contributing

Report bugs and suggest features in [GitHub issues](https://github.com/drishal/awui/issues). For a bug, include the output of `awui doctor`.

To work on the code, start with [AGENTS.md](AGENTS.md). It explains how the repository is organized, which conventions to follow and how to test your changes.

## License

awui is released under the [MIT License](LICENSE). See the [credits](docs/credits.md) for the projects it builds on.
