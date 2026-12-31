# Screenshots

These pictures show the real app on a throwaway `awui` server (port 4799, with its own config and
state folders). The chats are real runs on two small projects made for the pictures: a copy of this
repository and a `dotfiles` folder. They used Claude Sonnet, Codex, and DeepSeek through OpenCode Go
in Pi. Nothing of the author's own server or chats is shown.

Desktop shots are a 1600×1000 window at 2× (the usage one is 1600×1200), and phone shots are 390×844
at 2×. The theme is Catppuccin Mocha as a base16 `theme.yml`; `light.png` is awui's own light theme.
Three of them (`turn`, `tools`, `answer`) and `light.png` have the unified sidebar turned on.

| | |
|---|---|
| ![](turn.png) **A turn** in Claude Code: the prompt, the work folded into two rows, and the answer. | ![](tools.png) **An edit opened to its diff**, inside the turn's list of calls. |
| ![](split.png) **A side question.** `/btw` asks beside the chat, in a tab of its own, and **Add to chat** quotes the answer back. | ![](answer.png) **The end of a Codex chat:** what it changed, the commit it pushed, and the project's Git status. |
| ![](desktop.png) **The desktop app**, on the same server. | ![](terminal.png) **The terminal client**, with four chats in tabs and each edit's diff in place. |
| ![](start.png) **The start screen**, with a folder chosen and the recent sessions beside it. | ![](palette.png) **The palette** (Ctrl/⌘-K): sessions, actions, settings and themes. |
| ![](usage.png) **Usage:** tokens, cache share, cost and activity, by agent, model and chat. | ![](file.png) **The file viewer**, with **Mention file** to add the file to your message. |
| ![](light.png) **The light theme**, on the same chat as the first picture. | ![](phone-chat.png) **A phone**, at the end of that chat. |
| ![](phone-sessions.png) **A phone, the drawer** with recent sessions. | ![](phone-start.png) **A phone, the start screen.** |

## Taking them again

1. Build the app, then run a server on another port with its own `AWUI_CONFIG_DIR`, `AWUI_STATE_DIR`
   and a scratch `PI_CODING_AGENT_DIR`. Point `WORKSPACE_ROOTS` at the project folders.
2. Drive it with Playwright at `deviceScaleFactor: 2`. Open chats through the REST API
   (`POST /api/chats/resume`) and do the rest by role and name. Playwright's browsers come from
   nixpkgs through `PLAYWRIGHT_BROWSERS_PATH` (never `npx playwright install`).
3. For the desktop app: `awui-rune --live URL --realtime --script FILE --size 1600x1000 --scale 2 --at 10 --snap OUT.png`.
4. For the terminal client: `cargo run -p awui-tui --example tui-shot -- --live URL --keys …` prints
   the screen's cells as JSON, which a short script draws with a Nerd Font.
5. Look at every picture for anything private, then run `oxipng -o3 --strip safe docs/screenshots/*.png`.

Two things differ from a normal day. The Pi sessions' dates were spread over a month in the scratch
copies, and the usage picture leaves out the subscription limits, which belong to a real account.
