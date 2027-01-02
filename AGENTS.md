# AGENTS.md

Guidance for coding agents (Pi, omp, Hermes, Claude Code, Codex, OpenCode, …)
working in this repository. The README is the landing page and `docs/` is the
user-facing manual; this file is how to change the code without breaking what they promise. When the two
disagree, the code is the truth: fix whichever is stale.

## What this is

**awui** (agent web UI) is a local, private web UI for the **Pi**, **omp**
(oh-my-pi), **Hermes** (hermes-agent), **Claude Code**, **Codex**, **OpenCode**, **Grok Build**, and
**DeepSeek Harness** (dsh) coding-agent harnesses. **awui-tui** (also installed as `atui`) and **awui-rune** are the native
terminal and desktop clients, and **awui tern** draws the web UI natively in a Tern pane. The Node server remains the
reference implementation: the browser, the native clients, and Tern all speak its HTTP + SSE API.

```
browser (src/web, React)       ─┐
                                 ├─ HTTP + SSE ─▶ Node reference server (src/server, Express 5) ─▶ HarnessAdapter ─▶ pi / omp / hermes / claude / opencode / grok / dsh
awui-tui (crates/awui-tui)     ─┤                 127.0.0.1:4783 by default                        (one child process per live chat)
awui-rune (crates/awui-rune)   ─┤
tern (vendor/tern, TSP)        ─┘
```
The native `awui-serve` (`crates/awui-serve`) serves the same API and web bundle.

The harness is always the agent and the source of truth: its own models, auth,
settings, tools, trust decisions, and session files. awui only drives it,
renders it, and adds a few things on the side (checkpoints, pins, review
comments, notifications), each kept in awui's own state folder.

## Start here

Match the task to a guide before opening code:

| The task | Read first | Then |
|---|---|---|
| "Add support for <agent>"; one harness fails to start, resume, stream, or answer approvals | [docs/harnesses.md](docs/harnesses.md) | `src/server/harness/<id>.ts` and its stand-in `tests/fixtures/fake-<id>.mjs` |
| **Any UI work on any surface** (web, Rune, terminal): a new or changed control, card, list, dialog, or screen; "misaligned" or "looks wrong" | [DESIGN.md](DESIGN.md): the shared scale, component anatomy, layout rules, and the proof a UI change carries | then docs/ui.md below (web), `crates/awui-rune/src/theme.rs` (Rune), `crates/awui-tui/src/theme.rs` (terminal) |
| A part of the web UI is broken or "looks off"; restyle or move one; add any new control, card, pane, or menu | [docs/ui.md](docs/ui.md), section 0 (the procedure), then section 2 | Its region table: the component and `src/web/styles/<area>.css` |
| Messages wrong or out of order in every harness | [docs/ui.md](docs/ui.md), section 1 | `src/server/chats/chat.ts` (the reducer), `src/web/turns.ts` |
| A new route, setting, or tool rendering; a Tern or native client feature | [Making common changes](#making-common-changes) | The files it lists |

## Commands

| Command | What it does |
|---|---|
| `npm ci` | Install. Never `npm -g`, never `npx playwright install` (see Environment). |
| `npm run dev` | Backend under `tsx watch` plus Vite on http://127.0.0.1:5173 (proxies `/api` to the backend's port). |
| `npm run build` | `vite build` → `dist/web`, `scripts/build-tern.mjs` → `dist/tern` (the one-file Tern client), then `tsc -p tsconfig.server.json` → `dist/server`. The server entry is `dist/server/server/index.js`. |
| `npm run build:binary` | Packages the native `awui-serve` (`scripts/package-serve.mjs`): a tarball, AppImage, and `.deb` under `dist/packages`, with the native `awui-tui` staged beside it and embedded when cargo can build it. Needs Node, Rust (`rust-version` in Cargo.toml) and Zig 0.17: inside `devenv shell`, or a plain distribution's own (docs/install.md, "From source"). Built with Nix's libraries, a package is named `-nix-only`. |
| `npm run build:release` | The Linux package to publish: the same build against glibc 2.28 through `cargo-zigbuild` (`scripts/linux-compat.mjs`), refused if a binary still points into `/nix/store` or asks for a newer glibc. |
| `node scripts/set-version.mjs <version>` | Writes one version into every manifest and lock file (`--edge <commit>`: the version CI stamps on a commit's build, except on `main`, whose builds are the release's files; never commit that one). |
| `npm run build:release:desktop` | The desktop client as a release asset of its own (`scripts/package-rune.mjs`): the portable `awui-rune` packed with zstd, and its SHA-256. The release's tag must be `v` plus package.json's version: the installer makes the address from its own. |
| `npm run build:installer` | Windows only, after `build:binary`: the installer (`scripts/package-windows.mjs`, `packaging/windows/awui.iss`, Inno Setup 7), with the server as `awui.exe`, `awui-tui.exe` and `awui-rune.exe`. |
| `scripts/check-linux.sh` | In clean containers: `build arch\|debian [--rune]` runs `setup.sh` on a plain distribution, `package <tar.gz>` starts a package on six. Run it after changing `setup.sh`, the packaging, the build scripts, or a native dependency. |
| `npm start` / `bin/awui` | Run the legacy Node web UI + API from a checkout (the reference runtime; the native `awui-serve` is the packaged product). |
| `npm run typecheck` | Four projects: server, web, tests, the Tern client. **Run it before every commit.** |
| `npm test` | Vitest: `tests/unit/**` (and `tests/smoke/**`, which skips itself unless `SMOKE=1`). |
| `npm run test:e2e` | Build, then Playwright (`tests/e2e`) against the built server with fake harnesses on port 4791. ~12 min. |
| `npm run test:e2e:fast` | The same suite in parallel shards (`scripts/e2e-parallel.mjs`, rules in `scripts/e2e-plan.mjs`): one per four cores, 3–10 (`AWUI_E2E_SHARDS` overrides), one server each on ports 20 apart from 4801 (`AWUI_E2E_PORT_BASE`; `AWUI_E2E_PORT_A`…`D` name the first four), output in `test-results/shard-N`. ~6 min on a 36-thread box. Files run whole except one too big for a shard (app.spec.ts), packed by the per-test seconds in `tests/e2e/shards.json` (by file and title, so a moved test keeps its time and a new one counts as the median); `npm run e2e:shards` refreshes it from the last run's reports. A spec that starts its own server takes its shard's port plus an offset under 20 (team.spec +10, all-work +14). |
| `npm run test:tern` | Build first, then `bun --conditions=browser test tests/atui` (the Tern client against a stand-in Tern and a real server; `--conditions=browser` is Solid's reactive build and must not be dropped). |
| `npm run eval:normalizer [-- --sweep\|--live]` | The tool-card normalizer's eval (`tests/evals/normalizer-eval.ts`): recorded replay by default, no network; `--live` is opt-in, needs `CMD_API_KEY`, and spends money. |
| `awui doctor [--json]` | Checks config.yml, Node/Bun, each harness, workspace roots, the state folder's mode, the port, remote sign-in, herdr; prints ✓/!/✗ lines, exit 1 on a ✗ (`src/server/doctor.ts`). |
| `awui setup [--yes] [--json] [--agents LIST] [--sidebar agents\|inbox] [--theme NAME] [--service] [--desktop]` | Native binary only: the first-run questions as plain lines in a terminal (`crates/awui-cli/src/setup.rs`, rows from `awui_view::setup`); saves through a running server, else into config.yml. Without a terminal it asks nothing and saves only with `--yes`. |
| `awui setup mcp [--json] [--apply [harness]] [--yes]` | How awui's own tools reach each harness's chats (`src/server/mcp-setup.ts`); read-only unless `--apply`, which runs the harness's own command (Hermes's `mcp add`) after asking. |
| `awui jobwatch [--tmux NAME] COMMAND…` | Native binary only: a long command in its own tmux session, its log and exit code under the state folder's `jobs/`; a chat whose agent ran it follows the log as a background job. |
| `awui desktop` | The native Rune client is launched by the packaged `awui-serve`; this Node reference server refuses the command instead of starting Electron. |
| `awui install desktop` | Native binary only: downloads this version's `awui-rune` from its GitHub release (checksum, a trial start, one rename into `~/.local/bin`); `awui uninstall desktop` removes it (`crates/awui-cli/src/desktop.rs`). |
| `awui update [edge \| version]` | Native binary only, Linux: replaces `~/.local/bin/awui` (a copy or `setup.sh`'s link), `awui-tui` and an installed `awui-rune` with a release's files, or with CI's build of the newest `rust` commit that passed (`edge`), after a checksum and a trial start; asks before restarting the service (`crates/awui-cli/src/update.rs`). `./setup.sh --update` is the way back to a checkout's build. |
| `npm run tern` | The Tern client from a checkout (`scripts/use-tern.mjs` runs `vendor/tern/main.ts` under Bun with `--conditions=browser`; the native binary carries the one file `scripts/build-tern.mjs` writes to `dist/tern`, and `awui tern` runs it with Bun or Node). Needs a running server. |
| `npm run smoke` | Opt-in tests against the real installed harnesses. No model is called unless `SMOKE_MODEL` (and `SMOKE_CLAUDE_MODEL`, `SMOKE_GROK_MODEL`, `SMOKE_DSH_MODEL`) name one. |
| `node scripts/ui-shot.mjs <url> <selector> <out.png>` | Screenshot one element of a running UI and print every control's size, radius, padding, and font (`--phone`, `--narrow`, `--light`). See docs/ui.md. |
| `npm run set-password` | Store an scrypt login for other devices. |
| `npm run service -- install\|uninstall\|print` | The systemd user unit (`contrib/systemd/awui.service`). |

A change is done when `npm run typecheck`, `npm test`, and the relevant one of
`npm run test:e2e` (web changes) or `npm run test:tern` (Tern client changes) pass.
Server changes that the browser sees need e2e too. Native Rust client changes run
the Rust crate's own tests.

## Map of the code

```
src/shared/protocol.ts        Wire types and Zod request schemas: the only contract between server and clients.
src/shared/acp-command.ts      The custom ACP agent's one-line command form: literal argument splitting/joining and unique
                              reserved-harness-safe slugs; no shell expansion.
src/shared/acp-presets.ts      Dated, reviewed ACP invocation catalogue used by the web form; no live registry request.
src/shared/html-render.ts     Agent-rendered pages: bootstrap markup, theme payload, frame-height math (no harness types).
src/shared/awui-mcp.ts        awui's tool servers and tools as OpenCode names them (`awui-r-<id>`, `<server>_<tool>`); one scheme for server and clients.
src/shared/approval.ts        Which requests are plain approvals, and their Approve/Deny answers (the card and push notes).
src/shared/review.ts         Review pins (a line's hash, following it through later edits), the one prompt a batch of open
                              threads becomes, and the attribution rule (which lines a chat's own diffs wrote, and which
                              the file has since changed under).
src/shared/lineups.ts       Lineups (a name for each agent's model and level) and recipes as Settings → Agents lists them; awui-view's
                              lineups.rs is the same, held to one golden. Kept by the native server only (awui-http's shelf.rs).
src/shared/handoff.ts       A handoff's choices, one place for every client and the server: how it continues (`copy` or `summary`, and
                              the default and legality rules), the labels, hints, menu notes and the disabled reason.
src/shared/unified-diff.ts   Bounded unified-diff parsing shared by server and browser diffs.
src/shared/theme-scheme.ts   A base16/base24 scheme as data, its contrast-checked CSS variables, and the YAML awui writes; the
                              theme editor previews with the same roles the server serves.
src/shared/breakdown.ts      A changed file's pile (source, tests, generated) by glob, and the lines each pile holds: the
                              worktree/race card's chip, with the globs config.yml's `breakdown:` can replace.
src/shared/output-facts.ts   Facts read from a call's output (test runs, tsc/eslint, rg, git, installs, a PR URL, JSON
                              arrays); claims an output only when sure, and proposes every value it read as a
                              `ToolCandidate` (with the line it came from) for a later decision. The fold runs it once
                              per settled call; clients keep it as the fallback for old snapshots.
src/shared/eval-output.ts    What an omp eval cell printed, in the pieces its card draws: text, a shown value, `commit`'s file listing
                              and hunks, and the failure apart; a line that fits none of omp's shapes stays text.
src/shared/model-prefs.ts    A harness's model prefs (config.yml's `models:`: favorite, hidden, custom models) laid over its list; every model
                              menu (web, Tern, the native clients) draws with it, so the server never reshapes a harness's own list. web/model-prefs.ts is the page's store.
src/shared/model-frontier.ts   Compare's score chart: one key per model under any provider's id, a catalogue's scored models, and where the
                              dots, the frontier, ticks and names go (awui-view's model_frontier.rs is the same, held to one golden).
src/shared/time-words.ts, relative-path.ts   A duration or an age ("2m 5s", "3m ago") and a project-relative path, so the
                              server and every client word them alike (web/turns.ts re-exports both).
src/server/
  index.ts                    Startup: config, state-folder migration, registry, routes, listen, shutdown. A running server
                              writes server.json (port, pid) into the state folder for clients that have no port. Subcommands: the headless CLI,
                              `doctor`, `setup mcp`, `mcp`; `desktop`, `tui`, `tern`, `install`, and `update` refuse with the native command to use.

  app.ts                      Every route (Express 5), SSE, error mapping. All /api routes but health/login/logout need auth. POST /api/render additionally requires AWUI_RENDER_TOKEN; trusted /terminal-shell.html is a web entry that reuses those origin/message checks for the PTY iframe.
  embedded.ts                 The legacy runtime's embedded-asset fallback (empty from source); the native awui-serve bakes the web bundle, extensions, and version into its own build.
  compress.ts, static-web.ts  Text assets as brotli/gzip, compressed once and kept (compress.ts also gzips large `/api` JSON per request, and a chat's event stream when the client passes `?z=1`); static-web.ts serves the web folder and the binary's embedded copy through it (hashed /assets files immutable, index.html and sw.js never cached), and writes the theme a signed-in page boots with into that index.html (`data-theme`/`data-scheme` plus a `/theme.css?h=` link, never an inline style the CSP refuses); theme.ts retires that stylesheet on its first paint.
  cli-run.ts                  The headless CLI: `awui run|send|wait|chats` drives a server that is already running (found by `$AWUI_URL`, else server.json in the state folder), through the same JSON API the browser uses; it starts no harness and writes nothing.
  mcp-setup.ts                `awui setup mcp`: which harness gets awui's own tools per chat, and the one harness
                              (Hermes) whose single entry only its own CLI can make. Reads a harness's own `mcp list`,
                              never edits its config; `--apply` runs that command after asking.
  mcp-bridge.ts               `awui mcp`: the orchestration bridge on stdio for a harness config that names a program,
                              the embedded `extensions/orchestrate-mcp.mjs` (inert without a chat's variables).
  platform-win.ts             Native Windows process/env rules (shared by harness adapters and PTY lifecycle).
  assets.gen.ts               Checked-in empty registration for the legacy runtime; native embedding lives in crates/awui-serve/build.rs.
  config.ts, user-config.ts   Environment + ~/.config/awui/config.yml → ServerConfig. settings.ts edits config.yml for the Settings dialog.
  security.ts, auth.ts        Host/Origin/Tailscale checks, local vs remote, scrypt logins, signed cookies, lockout.

  chats/chat.ts               One live chat: the EventReducer folds HarnessEvents into ChatItems, the event log, SSE fan-out, commands.
  chats/manager.ts            Chat registry; one live writer per native session; idle reaping. An internal owner (Board rooms) marks a chat as driven, not the user's.
  boards/                     Board rooms, web-only: store.ts (strict atomic persistence, JSONL room records), manager.ts (CRUD + the ownership oracle ordinary surfaces filter by), events.ts (room SSE), scheduler.ts (one active turn per room, serial), turn-runner.ts (direct responders, one bounded consultation round), sessions.ts (bot session pool over ChatManager-owned chats), context.ts/consult.ts/budget.ts (pure envelope, control-document parser, caps).
  harness/types.ts            HarnessAdapter / LiveChat contract and the normalized HarnessEvent union.
  harness/registry.ts         One factory per harness; AWUI_HARNESSES selects them.
  harness/{pi,omp,hermes,claude,codex,opencode,grok,dsh}.ts   The eight adapters; codex-transcript.ts folds Codex's rollout files for a resumed chat and Usage across chats; hermes-gateway.ts is the attach to Hermes's own gateway (its control socket's public contract: rendezvous, `resolve-profile`/`identify` verdict, `session-ticket`) and hermes-canonical.ts the canonical session wire presented as the dialect the chat speaks; grok-transcript.ts folds Grok's ACP session updates (live and on disk), grok-host.ts reads Grok 2's own store (SQLite, protobuf) into the same folds, and dsh-transcript.ts decodes DeepSeek Harness's concatenated-zstd session log and folds its ACP updates. acp-client.ts is the one ACP transport (Grok, DSH, and config.yml's own agents share it), acp.ts the adapter config.yml's `harnesses.acp` entries become, and acp-updates.ts the generic ACP update fold. fake.ts is the deterministic test adapter.
  harness/opencode-server.ts  OpenCode's one shared `opencode serve`: started when needed, awui's password, events by session.
  harness/opencode-messages.ts  OpenCode's messages, models, forms, permissions as awui's (pure, against recorded shapes).
  harness/opencode-tools.ts   awui's render and orchestration MCP servers registered per chat on the shared server, and the session rules that scope them.
  harness/awui.ts              The Awui chat harness: a read-only `pi` child (subclass), own agent dir, write/exec tools denied; loads render_html + eval_python, not rewind. Web-only; its Settings can link the user's pi login into that dir (awui-settings.ts).
  awui-settings.ts             The Awui harness's provider settings: edit its isolated agent dir's models.json (keys never echoed; pi-shaped fields survive saves), plus the opt-in that links the user's pi auth.json in and seeds Pi's providers once.
  harness/agent-events.ts     Pi-family event and transcript normalization (Pi and omp share it), what a Pi
                              result says as facts, and the one row-family classifier (`toolKindOf`); historyToItems.
  harness/context-reading.ts  A context figure whose window follows the model: the last tokens a harness stated over the window of the model in
                              force now (awui-harness's context_reading.rs is the same).
  harness/earlier.ts          What a session holds from before the compaction its transcript starts at (the notice says `earlier`), for reading and for handoffs.
  harness/session-files.ts    Pi/omp session JSONL: active branch by parentId, fork and seed writers.
  harness/claude-sessions.ts  Claude Code's session files.
  harness/streamed-input.ts   A call's naming arguments (path, command) read from JSON still being written, so its row can say them early.
  harness/jsonl.ts            Streaming JSONL reads (never a whole session as one string) and `foldJsonlFile`: a listing's metadata folded once, then resumed from the saved byte offset as the append-only file grows; `FoldStore` keeps that progress in the state folder (`fold-<name>.json`) so a restart only stats each file.
  normalizer/                  The optional model behind tool cards, off by default: reader.ts (what a chat model is
                              asked and how its answer is checked against the output, and a job's progress patterns;
                              app.ts's `ask` puts the question in a hidden read-only chat), systemone.ts (the one System One request builder and reply reader every
                              decision service shares), redact.ts (the clip and secret scrub, `buildEgressState` the only
                              state a backend ever receives), cache.ts (a decision per digest, 2 000 / 7 days,
                              never the output), config.ts (config.yml's `normalizer:` block resolved, keys
                              included, server-side only), service.ts (the backends, eligibility, questions,
                              the probability gate, the budgets, and the decision services' only `fetch`).
  harness/tool-diff.ts        Every harness's edit result → one DiffLine[] shape.
  harness/subagents.ts        Delegation calls (omp task, pi-subagents, Claude Task) → SubagentRun[].
  harness/render-extension.ts The render_html and orchestration extensions' files, the -e args that load them (Pi/omp), and the orchestration MCP server's file.
  harness/render-token.ts     render and orchestration tool names (MCP names from the catalogue); a render result's details.htmlRender → HtmlRenderRef, spoof-guarded.
  html-render.ts              Agent-rendered pages under the state folder, addressed by id, one owner chat each.
  pinned-pages.ts            Team page pins (bot or room), bounded versions, state-folder persistence; guests.ts also carries page-only links.
  harness/handoff.ts          Cross-harness handoff: portable seed transcript, the briefing prompt, and the whole copy (`wholeSeed`, the numbered
                              `recordPrompt` a target that cannot store turns reads, `turnItems` for `handoff_read`).
  handoff-grants.ts           Which source chat a handed-off chat may read with `handoff_read`, by session (state folder, newest 500).
  harness/deferred.ts         Resume-without-waiting: show the file's transcript while the harness starts.
  checkpoints.ts             Per-prompt work-tree snapshots in a shadow git repo; turn undo.
  workspaces.ts              Realpath confinement for folder browse and every project lookup, refusing outside-root replacements.
  envelope.ts                 The hidden envelope: markers, escaping, and the visible remainder of a send that is one contract; Board consultations are the first user. Also the `<memory>` block a recalled prompt carries, and the prompt without it.
  book/                       The shared memory (config.yml's `memory:`, off by default): book.ts and store.ts keep pi-book's Markdown layout under a lock, search.ts and recall.ts find what a prompt needs, archive.ts reads past Pi sessions, tool.ts is the `memory` tool, service.ts what the rest of the server calls, capture.ts the pure transcript/prompt/reply rules, model.ts the one bounded capture POST, capture-queue.ts the background capture and journal-expiry pass after a run settles.
  web-tools.ts               The pi-web-access proxy (`memory.web`, off by default): finds the installed package, one lazy stdio MCP child for the whole server, and `web_search`, `fetch_content`, `get_search_content` for every allowed harness.
  worktrees.ts               Managed isolated Git checkouts under `<project>/.awui/worktrees`, with per-workspace lock root and atomic metadata; prune refuses a dirty tree, `checkout-pr` checks out an existing PR's head branch isolated, and `archiveMerged` archives a checkout only when its PR merged, the tree is clean, and identity matches.
  handoff-writer.ts          A handoff's briefing writer: a fresh, hidden chat with none of awui's tools (`chat.purpose`, `manager.create`'s `bare`), opened read-only (`OpenChatRequest.readOnly`, honoured only by an adapter that declares `supportsReadOnlyOpen`: Pi and omp with only their reading tools, Claude Code in plan mode, Codex read-only, Awui) that reads the chat as a record, writes it under the skill's six headings within a 120 s bound, and is closed; any failure is a reason, and the summary from code is sent instead. Its session is hidden through `routineRuns.hideSession`.
  pr-writer.ts               The GitHub panel's "Write with <agent>": the branch's commits, stat, a 40 KB diff and the chat's last prompts, framed as data for a hidden read-only writer (handoff-writer.ts's `runWriter`, the chat's own harness and model), and its TITLE/BODY answer read back; it only fills the form.
  handover.ts                Sessions handed to a native CLI: an exact quoted resume line and lock, reclaimed once no native lease holds it; never a second writer.
  orchestration/scope.ts     The write-scope guard for a delegated task: glob-normalized assignment, a private scratch dir under `<project>/.awui/scratch`, and the verdict for a tool call or a harness permission request; pure, so the counts and rows read one wording.
  orchestration/residents.ts Per-caller native-session/purpose identities plus bounded redacted memory; resume through same ordinary chat never transcripts; grouped results wait for all members before one durable wake.
  races.ts                   A comparison recorded: each worktree member's fork point, live status, counts and one file's diff; picking a winner (keep, or apply into a clean checkout at the fork point, never committing) and cleaning up a loser git agrees to drop.
  terminal.ts, terminal-backend.ts, session-sweep.ts  Bounded project PTYs: real @lydell/node-pty for source/Node, Bun.Terminal in the compiled app. Validated cwd, on close (last disconnect, Close, server exit, an exited shell's eviction) SIGHUP+SIGCONT to every process group of the shell's session (session-sweep.ts: /proc on Linux, the tty via ps on macOS; never the server's own session; shell's group first) then a SIGKILL of only the shell's own group after the grace (Linux: only if its /proc start time still matches the one recorded at creation; shutdown waits out the grace through `drain()`), 1 MiB replay, 60 s exit retention, then the eviction hangs up (never SIGKILLs) what the exited shell's session still holds; macOS cannot sweep an exited shell (no tty, so `scanSession` returns `[]`). Never a shell-pipe wrapper; only explicit interactive shells.
  binary-runtime.ts          Browser preview's CommonJS package beside the executable. The trusted PTY page is src/web/terminal-shell.html, not a server module.
  render-preview.ts          Authenticated bounded Chromium capture of an agent's own stored page; in-memory fixed-origin rendering, no other network/fetch/cookies/storage, timeout, console cap and certainly no app frame sharing.
  render-browser.ts          Per-chat saved-page actions through `browser_action`: bounded selectors and read/mutate/screen actions, fixed in-memory origin and serialized scopes; owner-disposed tabs, never arbitrary URLs, eval scripts or resource may open remote cookie state.

  stacks.ts                  Stacked pull requests per project: "stack above #N" makes the PR below's head the target, the ordered stack saved in the state folder, merge-through bottom-up with `gh pr merge --merge` only; per-layer status and checks from the same bounded gh calls.
  pr-watches.ts              Opt-in PR poller keyed by one chat's native session; dedupe, retries, actual gh check/run logs and per-session repair markers. Polling never invents a transcript; uses real workspace IDs.
  github.ts                  Bounded local gh/git workflows: existing-PR lookup, explicit push, PR create, PR detail by number, normalized checks; never reads or sends credentials to a browser.
  pr-tour.ts                  Bounded `gh pr diff` reading order and in-memory head-aware tour cache; no review/approve verdict or harness writer.
  overview-events.ts          Bounded live metadata-only stream for chat status and room summaries (500 events max, no transcripts). UI shares one EventSource per tab with fallback full refresh; native IDs remain harness-scoped and disposed clear live/asking status.
  paste-store.ts             1 MiB file-backed large pastes in /tmp, seven-day retention, delete-on-unsent and bounded expiry sweep; agent reads actual retained file paths.
  routines.ts, routines-timer.ts, routine-runner.ts, routine-runs.ts  Server-owned scheduled prompts: bounded store, one due claim before launch, next-slot retry across overlap failures; a run is quiet (its verdict is posted, quiet, or failed, kept in the run history, and its session is hidden from the user's list).
  direnv.ts                  Project .envrc evaluation for harness spawns and explicit terminal semantics, isolated/cached by validated project directory.
  git-actions.ts, checkouts.ts, session-order.ts   Stage/unstage/commit action guards, branch/worktree grouping, hand-ordered session arrays.
  project-upload.ts          One new file into a validated workspace root, exclusive create, 8 MB route cap.
  theme.ts, theme-library.ts  The active scheme (config.yml's `theme_scheme` from the library, else theme.yml) and the library itself:
                              ~/.config/awui/themes/<id>.yml, slug ids, every write parsed then normalized, symlinks read-only.
  harness/jobs.ts, child-process.ts, event-hub.ts   Background worker state, bounded child RPC lifecycle and event buffering.
  harness/job-files.ts        A running background job's own output file (Claude Code's `run_in_background`, `awui jobwatch`'s log), followed
                              once a second into its widget and tail; Rust's twin is awui-harness's job_files.rs, the launcher awui-cli's jobwatch.rs.
  git.ts, git-status.ts       Hardened git runner; the composer's git row.
  image-store.ts, notify.ts, limits.ts, accounts.ts, run-command.ts, state-file.ts   Side features (see their header comments).
  agent-status.ts             The status line an agent sets for its chat (the orchestration `set_status` tool): one
                              word plus one bounded sentence, per native session, drawn in the sidebar and header.
  acp-registry.ts             The Add dialog's ACP Registry list: fetched only when asked (8 s, 1 MiB), one entry per
                              agent for this platform, kept a day in the state folder, and its CDN icons proxied
                              through a sanitiser (`/api/settings/acp/registry`, `…/icons/:id.svg`; this machine only).
  model-scores.ts             The Compare chart's scores (`model_scores`, off by default): Stencil's public catalogue, one plain download a
                              day at most, the scored models kept in the state folder. Rust's twin is awui-http's model_scores.rs.
  orchestration/decisions.ts  The decision gate behind a delegated worker's `request_decision` tool: a recorded
                              question and answer per task (caller-stable `decisionId`, a denial's corrective reason),
                              pending across a restart, never auto-answered; the parked call and the ledger are the
                              orchestrator's, the transcript item and the answer route are Chat's.
  project-config.ts           A project's checked-in `awui.yml` (base ref, shared symlinks, one setup command) as
                              untrusted input: its hash, the trust recorded in the state folder, and its status.
  suggestion.ts               The suggested next prompt: the setting, the instruction a harness without its own feature is asked, and which answers may be offered.
  session-modes.ts            The permission mode a person picked, per native session (state folder, newest 500), put back on resume and carried by
                              a fork; never for a read-only open or a room's chat.
  resume-intent.ts            Sessions that were running when the process stopped: one "Resume working." on their next open, never a harness started by a restart.
  idempotency.ts             An `Idempotency-Key` on a mutating request: one answer per key, ten minutes, in memory.
  review-threads.ts           Review threads per chat in the state folder (pins, notes, resolve, line moves), bounded and pruned.
  attribution.ts              A chat's edited files as they are on disk now, hashed line by line (bounded, through the file
                              viewer's confinement), for the review panel's "written by the agent" marks.
  second-opinions.ts          One turn sent to another harness, recorded per chat in the state folder (bounded), plus the
                              reply's opening words read back from that chat each time it is listed.
  guests.ts                   Expiring guest links (one chat or one pinned page), SHA-256-hashed token and browser binding, one
                              browser per link, a text-only history, and an owner-reviewed message queue; the web
                              view is `src/web/guest-view.tsx` (standalone /guest/:token, outside the app shell).
  device-host.ts              Device hosts (G13's interface): an emulator/simulator farm a future terminal surface
                              could drive; one read-only listing route (`GET /api/devices`), the fake host
                              (tests/helpers/fake-device-host.ts) is the only implementation, real adb/xcrun
                              integration and device verification are outstanding.
  project-files.ts            A project's files for @mention pickers (git ls-files, else a bounded walk).
  project-icons.ts            A project's badge icon: the person's pick (a glyph or two characters, a hue; state folder), the repo's raster
                              logo (fixed names, realpath-confined, magic bytes, never SVG), else the glyph of what the folder holds.
  project-search.ts           Search in project: bounded `git grep -F` (else a scan of project-files' walk).
  file-view.ts                The file viewer: one of the project's own files (project-files' list), realpath-confined, bounded.
  saved-prompts.ts            Saved prompts: the server's list for every device, names unique, bounded, in the state folder.
  agent-presets.ts            Agent presets: the native clients' named harness + model + level + permission-mode bundles, one list on the server for every client, replaced whole, names unique, bounded, in the state folder.
  usage-report.ts             Usage across chats: each session's calls (adapter.readUsage), added up by day, harness, model, chat.
  model-catalog.ts            The start screen's models, levels, and default per harness and project: served at once, refreshed behind, saved across restarts.
  chat-search.ts              Search every chat: the sidebar's sessions read (never started), matched, bounded, cached per version.
  herdr.ts                    herdr's JSON socket: its panes by session (sidebar marks, the resume guard), focusing one; the native TUI reports through it.
  harness/plans.ts            A plan call's plan (ExitPlanMode, plan_mode_complete) onto its tool item, bounded.
src/web/                      React 19 + Vite client. App.tsx is the shell; components/ the pieces; styles.css imports
                              styles/*.css (one file per area) in cascade order. docs/ui.md maps which part is where.
  api.ts, stream.ts           fetch wrapper (ApiError) and the reconnecting SSE stream.
  turns.ts                    Items → turns (prompt, process fold, answer); shared with Tern and the native TUI.
  rotation.ts                 Free context rotation: the 80 % offer, its words, and the read of a chat's own context figure.
  attribution.ts              The review panel's attribution hook: the server's present-line read over shared/review.ts's rule,
                              grouped per edit and counted per file. Only the review panel asks (the transcript's diffs would
                              re-index the chat on every streaming event).
  tool-kinds.ts               The kinds of tool a run used (the card header's icon stack, an MCP server's monogram) (pure).
  gestures.ts, launch.ts      Phones: edge swipe, sheet drag, long press (pure deciders + hooks); the installed
                              app's shortcuts, shares, and prompt links (?new, ?sessions, ?share, ?prompt).
                              public/sw.js: push, Approve/Deny from a notification, the share target, the
                              offline page (it never caches the app).
  morph.ts                    One surface across a swap: what leaves a screen leaves its box behind (`handoff`), what arrives glides from it (`land`); FLIP on the Web Animations API for an element handed between mounts (a view transition needs both ends named in one DOM update), `motionOff` the one reduced-motion check for element.animate() (queue-glide.ts is its older, queue-only cousin). Its `viewTransition` is the only view transition the app starts, and only for a whole-surface swap the guard allows: nothing visible streams (never a snapshot of a transcript), no handheld screen, no reduced motion, platform support. Settings' section change names just its detail pane.
  turn-time.ts                A turn's time and speed as hover text: the prompt's clock time, the answer row's "24s · first token 1.2s" (pure; nothing unknown is shown).
  waterfall.ts                A turn's time as rows on a nice axis (steps, calls, subagent runs, the slowest call), for the Timing dialog (pure).
  sticky-prompt.ts            The sticky prompt bar: which turn's prompt has scrolled out above the view (pure; StickyPrompt.tsx measures and draws).
  memory.ts                    The Memory dialog's pure view: chapter groups under You/project, scoped searches, hit groups, and bullet rows (pure).
  components/MemoryDialog.tsx, MemorySettings.tsx  The shared memory browser (chapters/appendices, search, add/edit/delete with Undo) and Settings → Memory's switch, folder and status; styles/memory.css.
  toast-stack.ts              The notice stack: order, the cap of three plus "+N", merging a chat's repeats, timers that hold while hovered (pure; ToastStack.tsx draws it).
  unified-navigation.ts       The unified sidebar's per-browser choices (on, grouped by project), the inbox rule (sessions worked in
                              here: the server's `inbox` mark, or pinned, asking, running; settled and snoozed into folds), stable
                              row order, and Browse's filters (pure). No transcript mirror or harness switch.
  components/UnifiedRecentSidebar.tsx  The experimental unified inbox: nav rows, one Sessions list led by harness logos, Settled and
                              Snoozed folds, Team through the classic list. The classic Sidebar is restored when turned off.
  sidebar-filter.ts           The sidebar's filters: the quick chips (Running, Needs you, Today) and the hide menu (sleeping, default
                              branch, started by a routine or an agent): matching, counts, provenance text, and the narrowed overview.
  session-state.ts, sidebar-view.ts, recent-view.ts, team.ts   The sidebar's pure models: a row's title, facts and state (its words are the button's
                              `aria-description`, never a native title); which view lists sessions (Recent, Projects, Team) kept per browser; the flat
                              Recent list and its sections; the Team mode (bots, their threads, rooms).
  model-rows.ts, model-pour.ts, model-flow.ts   The model picker: its filters and what a row says (pure; awui-view's model_rows.rs is Rune's twin, held to one
                              golden fixture), the panel pouring out of its chip, and the gliding highlight and sliding rows; components/ModelRow.tsx draws a row.
  model-scores.ts, components/FrontierChart.tsx   Compare's score chart: the server's scores as one store, and the drawing over the list.
  chapters.ts, turn-spy.ts    Conversation chapters from the genuine prompt turns, and which turn the viewport shows (one scroll listener, shared by the
                              tick rail and the Active work panel's chapters card).
  measure.ts, focus-trap.ts   Placement boxes read through a control's press scale (`boxOf`); what is focusable in one surface and how Tab wraps at its ends
                              (the phone drawer's trap).
  document-reader.ts, work-recap.ts, forecast.ts   Reading a project document beside the chat (safe GFM, outline, source); a Work recap built only from
                              the server's tool facts; the usage report's seven-day runway and a limit window's pace.
  stream-tail.ts, effort-spring.ts, capillary.ts, model-capabilities.ts   The streaming answer's unfinished Markdown marker (code never counts); the effort
                              slider's liquid engine; the Appearance → Motion attribute the fluid styles read; what a model picker may say of a model.
  turn-markdown.ts            Copy turn as Markdown: the prompt, one line per tool call with the replies between, the answer (pure; no diffs or output, bounded; export.ts is the whole chat).
  find.ts                     Find in chat: matches and the folds to open (Conversation walks and paints the DOM).
  prompt-history.ts           ↑/↓ recall of a chat's sent prompts in the composer.
  list-continue.ts            Markdown lists in the composer: Shift+Enter continues one, Tab indents it.
  compare-runs.ts             The Compare dialog's runs: add, remove, change an agent and keep its model where the new one offers it (pure; awui-view's
                              compare_runs.rs is Rune's twin, held to one golden).
  side-pick.ts                Who answers a new side question (harness, model, level): what the form shows and the part a request carries (pure).
  prompt-link.ts              Prompt links (?prompt=): hidden characters taken out, a link made.
  open-chats.ts               Where this browser's open chats are listed (the strip while there is another, always, or a sidebar section) and
                              what a row of that list says (pure); components/OpenChats.tsx draws the section, the menu and the header's button
                              (awui-view's open_chats.rs is Rune's twin, drawn by crates/awui-rune/src/open_chats_ui.rs).
  start-drafts.ts             The words of chats nobody has sent yet, by the draft tab that holds them (browser storage; pictures in memory).
  stash.ts                    The prompt stash: drafts parked in browser storage, images within a budget.
  token-estimate.ts           The draft's size in tokens while typed (a rough estimate) and its share of the context; the ring draws it.
  limit-stop.ts               A run stopped on a usage limit, and when the limit resets.
  limit-words.ts              Subscription limits in words (whose account, window usage level, reset timing); pure, shared by limits.ts and the Tern client.
  attention.ts                What needs you: the title and favicon count, and the chime.
  saved-prompts.ts, prompt-blanks.ts   The # menu's list (the server's, kept in step) and its {{blanks}} (pure; Tern and the native TUI use them).
  chat-actions.ts             A pane's chat actions (send, stop, answer, configure, handoff), for the chat beside the main one.
  usage.ts                    Usage across chats, for drawing: short numbers, the cache's share, day labels, bars by harness.
  dashboard.ts                The agent dashboard's board: columns (needs you / working / done), delegated children nesting
                              under their parent, the project and pull-request filters (pure; Dashboard.tsx draws it).
  session-preview.ts          One session's hover-card preview, fetched once per version and shared by the sidebar's card
                              and the dashboard's cards; the one-line clamp a card shows.
  highlight.ts, file-bus.ts   The file viewer's colours (a small tokenizer, no dependency); opening it from any path on the page.
  shortcuts.ts                Every key the app answers: the shortcut sheet's table, and the palette's hints.
  launch-draft.ts             Settings → Agents' launch editor, the pure side: a built-in harness's command, arguments (one per line) and
                              its variables as rows whose stored values the page never sees (empty keeps one); the patch and its refusals.
                              components/LaunchEditor.tsx draws it under the row (AgentList's gear, on the unfurl spring).
  instance-draft.ts           Settings → Agents' instances, the pure side: a built-in harness again under a name of its own, its id fixed at
                              creation (`claude-work`), its folder variable as its launch's first variable; components/InstanceList.tsx draws it.
  setup.ts                    The first-run screens' pure side: which agents were found, what each row says and offers, and the one settings
                              patch; components/SetupScreen.tsx draws it, the routes and the agents' logins are awui-http's setup_routes.rs (native only),
                              and Rune's twin is crates/awui-rune/src/setup_ui.rs over awui-view's setup.rs.
  agent-order.ts              Settings → Agents' harness list: the stored order applied, a move, the start harness (the first on and available), and the
                              switch that never turns off the last one on (pure); components/AgentList.tsx drags it with header-order.ts's geometry.
  header-order.ts             The chat header's icon row in the person's order: a stored order made whole, a move among the shown icons written back
                              with the hidden ones left in place, and the drag's slot and step-aside geometry (pure); components/HeaderTools.tsx drags it.
  pane-widths.ts              Every pane beside the chat (side chat, terminal, GitHub, document, Active work) as wide as last dragged: bounds that leave the chat 360px, keys, widths saved per browser only once set; components/PaneResizer.tsx is the handle on each pane's inner edge.
  island-motion.ts            How the status island moves, as numbers: a spring per part damped for the trip it makes, and the neck to its bubble (pure).
  island.ts                   The composer's status island as rules: which live thing the pill names, which waits in the bubble, and which changes
                              peek (pure; components/StatusIsland.tsx draws it, awui-view's island.rs is the same model for Rune's island_ui.rs).
  sheet-pour.ts               The file viewer (and the context panel's Git sheet) poured out of the row that was pressed, and back
                              into it (model-pour.ts moves them); components/lazy-file-viewer.ts has the viewer's chunk ready by then.
  voice.ts, voice-flight.ts   Dictation's pure side (time, where the words go, how loud a moment is) and the drop that carries it between the mic, the
                              island and the caret; components/Dictation.tsx records, components/VoiceFace.tsx is the island while it listens.
  status-place.ts             Where the composer's status pills sit (config.yml's `status_place`): the context panel's slot the composer
                              portals its stack into (a phone's sheet under `auto`, everywhere under `panel`), and the counts its button shows. `composer` is Settings' "Live Island": the island
                              takes in the whole Active work panel (island.ts's `panel`), and the panel and its button go.
  project-work.ts             The races, second opinions and review threads those cards list, read once for the panel or the island;
                              components/warm-lazy.ts is a lazy component that can be fetched ahead (the file viewer, the panel's cards).
  project-icons.ts            The badges' icons (SessionsOverview.icons, saves laid over them) as one store; ProjectBadge, ProjectGlyph
                              and ProjectIconDialog draw them and the picker.
  themes.ts                   The theme choices as one list for the theme menu, the palette, and Settings (System, Light, Dark, then
                              theme.yml and the library), the current pick, and the library read; theme.ts paints a preview without saving.
  components/ThemeMenu.tsx, ThemeLibrary.tsx, ThemeEditor.tsx, ThemeSwatch.tsx   The sidebar's theme menu (hover previews,
                              click saves), Settings' scheme cards (upload, edit, duplicate, export, delete with Undo), the
                              base16 editor (portaled to <body>, preview from shared/theme-scheme.ts), and the small swatch; styles/themes.css.
  overview-stream.ts          One EventSource per tab (reference-counted) for lightweight session statuses and room summaries; reconnect/full-refresh on gap.
  context-panel.ts             Dedupe actual subagents by native reported run identity; count background jobs, unfinished delegated workers and valid per-browser folds from the existing snapshot, not session-shared new state.
  side-tabs.ts                 The tabs of the split's right half: the parent's open side chats, then the ordinary chats opened there, in their opened order, which neighbour a closed one leaves shown, and what each tab says (pure; SidePane keeps the lists for the page's life, components/SideTabs.tsx draws them).
  side-history.ts              Where a side chat's own turns begin: how many of the turns on show are its parent's copies, which "Context from …" stands for (pure; awui-view's side.rs is the same, held to one fixture).
  side-quote.ts                "Add to chat": a side chat's newest answer as a quote for its parent's draft, or null when there is none safe to quote (pure; awui-view's side.rs is the same, held to one golden).
  components/ContextPanel.tsx  Borderless per-chat right rail and ~280 px detail for workers, runs, jobs, pending human questions, project races/opinions/review and usage. Links open true child/tool/review views; activates no agent nor approval.
  shared/overview-events.ts  Shared reconciliation: known rows patched in place, unknown ids cause full refresh; asking cleared only by a current snapshot/delta.
  components/WorktreePicker.tsx, CompareDialog.tsx  Git-checkout creation/reopen/dirty-safe prune, and one-prompt isolated fan-out with independent chat streams.
  styles/worktrees.css, terminal.css, github.css  Project work panels and native GitHub action styles.
  terminal-shell.ts (document entry)  The terminal's own document (its CSP adds only 'wasm-unsafe-eval'): loads the engine before it handles `start`, creates a real PTY, and uses direct origin messages for lifecycle and resize, never command forwarding. All input (keys, pastes, mouse, the terminal's replies) leaves through one serialized write queue.
  terminal/                   The terminal's engine and drawing: ghostty-vt-1.1.0-small.wasm (the official libghostty-vt build, MIT, with GHOSTTY-LICENSE; scripts/fetch-ghostty-vt.mjs re-verifies its SHA-256), vt.ts (typed bindings: every struct layout read from the module's type description; screen, dirty rows, cells, modes, key/mouse/focus/paste encoders, selection, theme, replies), keys.ts (a key event -> bytes, copy, native paste, or ignore; the encoder injected), metrics.ts (cells in whole device pixels, the grid within the server's 10-400 x 4-120), paste.ts, pointer.ts, frame-scheduler.ts (no animation frame while idle), painter.ts (Canvas2D rows), surface.ts (the DOM, events and observers around it; a cursor that never blinks; a hidden <pre> mirroring the screen text), box-glyphs.ts (box-drawing and block characters as whole-pixel rectangles), replay-guard.ts (a reconnect starts the screen over and its `replay` events are not answered).
  components/TerminalPanel.tsx  Bounded child iframe header/status only; server always uses TerminalManager, and makeTestApp's terminal creation needs explicit withTerminal:true.
  components/GitHubPanel.tsx  Existing/current PR display, explicit push and bounded PR create/checks.
  components/PrTour.tsx       File-by-file PR reader: current diff, source/tests/generated/mechanical navigation, stale-head warning and explicit rebuild.
  components/HtmlRenderFrame.tsx  An agent's page in its sandboxed frame: the theme it is given, the height it reports, and Pin page.
vendor/tern/ (src/tern/)      The Tern client (`awui tern`): the client state and pure helpers under vendor/tern/src/atui, drawn as one inline Tern surface
                              through the Tern Surface Protocol (@stencil-hq/tern). app.ts: the controller (effect → view,
                              keys, menus); view.ts the conversation (web/turns.ts as Tern nodes); dock.ts the composer card,
                              requests, status strip; tray.ts the tray of work running beside the answer (Tern draws and folds it, and only as the
                              dock's own child); status.ts the chat's state for Tern's sidebar and inbox (OSC 7501); overlays.ts the picker sheets and caret menus; draft.ts the composer's
                              text (pure, Tern never edits it); models.ts what the model picker says (logos, providers, effort);
                              usage.ts the Usage overlay (figures from web/usage.ts, then its nodes);
                              timing.ts the Timing overlay (web/waterfall.ts rows); context.ts the context panel (the ring, its
                              categories, web/sparkline.ts growth, session usage); find.ts find in chat (web/find.ts matching,
                              the node ids to reveal); look.ts the palette and the one stylesheet (awui.* roles).
extensions/rewind-to.ts       A Pi/omp extension the server loads into its children (-e) for in-place Edit/Retry.
extensions/render-html.ts     A Pi/omp extension registering render_html, which publishes an HTML page into the chat.
extensions/render-html-mcp.mjs  The same tool as an MCP server (stdio JSON-RPC, no dependencies), for Claude Code.
extensions/orchestrate.ts     A Pi/omp extension registering the orchestration tools from the server's catalogue (delegate_task, thread_wait, …).
extensions/orchestrate-mcp.mjs  The same tools as an MCP server, for Claude Code, Codex, and DSH.
extensions/eval-python.ts     An awui-harness extension registering eval_python: runs a snippet in a scratch tmp dir (no workspace).
extensions/acp-flow.mjs       A DSH Cordis plugin, loaded per chat by a --patch overlay: runs the stock ACP bridge inside it and streams live text as _acp-flow/assistant_stream.
contrib/                      systemd unit and home-manager modules (templates; users copy them).
tests/unit                    Vitest. tests/helpers/app.ts builds a real app with fake adapters (makeTestApp).
tests/evals                   Deterministic real-tool orchestration failure/repair replays: same-request dedup, scope guard, cancellation interrupt, blocked group wake, recovered interrupted once-only report. normalizer-eval.ts / normalizer-replay.test.ts: the normalizer's labelled corpus replayed with fetch stubbed (no network), the scoring module `scripts/normalizer-eval.mjs` runs.
tests/fixtures/normalizer     The normalizer's labelled traces and recorded replies (bodies marked "source": "synthetic" until a live run replaces them).
tests/fixtures                Scripted stand-ins: fake-omp.mjs, fake-hermes.mjs, fake-claude.mjs, fake-codex.mjs, fake-grok.mjs, fake-dsh.mjs, fake-acp.mjs, themes/.
tests/e2e                     Playwright. global-setup.ts starts the built server with AWUI_HARNESSES=fake,fake-b.
tests/atui                    bun:test against a real server: the Tern client driven through a stand-in Tern
                              (handshake, frames applied to a document, acks). Run with `--conditions=browser`.
docs/harnesses.md             Adding or fixing a harness: the contract, capabilities, every file a new one touches, tests, pitfalls.
DESIGN.md                      The design language for every surface: the shared scale (insets, radii, heights) mapped to web, Rune and the terminal, component anatomy, layout rules, the failures that taught them, and the proof a UI change carries. Read first for any UI work.
docs/ui.md                    Finding and fixing a part of the web UI: regions → components → styles → e2e specs, tokens, a sandbox, measuring.
docs/install.md, configuration.md, usage.md, terminal.md, architecture.md, security.md, theme.md, testing.md, credits.md
                             The user guide the README points at: install (release, source, desktop, service), settings, the interface, the terminal clients, the harnesses, security, theming, tests, credits.
scripts/                      dev.mjs (npm run dev), set-version.mjs (one version into every file that states it), package-serve.mjs (the native package), package-rune.mjs (the desktop client `awui install desktop` fetches), package-windows.mjs (the Windows installer, from packaging/windows/awui.iss), zig-packages.mjs (a Zig package fetched before the terminal engine builds, so an unreachable Codeberg cannot crash Zig), linux-compat.mjs (what a Linux binary needs, and the environment that builds one for old glibc), check-linux.sh (both proven in containers), use-tern.mjs, build-tern.mjs (the one-file Tern client the binary embeds), service.mjs, set-password.mjs, ui-shot.mjs (see Commands), rune-align-check.py (Rune's edge-alignment guard: every scene's --tree, text or child cards within 6 px of a container's edge; run before merging any Rune UI change).
design/                       App icon drafts. .todo/ is gitignored: private notes, never committed.
```

Every source file opens with a comment saying what it is for and why it is
shaped that way. Read it before changing the file.

## The Rust workspace (the port that is replacing the TypeScript server)

The Rust port runs beside the Node server and is checked against it: **the TypeScript server and its tests are the golden**
(parity fixtures, recorded wire shapes). When Rust and TS disagree, TS is right until a decision says otherwise. Work happens on
the `rust` branch; merging to it is routine, `main` needs the owner's approval. `.todo/` is gitignored, so a git worktree does
**not** contain the plans: whoever briefs you pastes what you need, or says to read the main checkout's `~/awui/.todo/notes/`.

| Crate | Owns | Never |
|---|---|---|
| `awui-proto` | Wire types shared by server and clients (what routes and SSE frames carry) | logic, IO |
| `awui-api`, `awui-client` | Sans-IO request/SSE/replay rules; the blocking native HTTP client (ureq) | threads in `api` |
| `awui-view` | View models every native client draws (chat fold, turns, sessions, computers, PRs) | drawing, presentation state |
| `awui-core` | Config, state folder JSON, theme, settings writer, git; no HTTP | HTTP types |
| `awui-harness` | The harness boundary and the fake adapter used by tests | SDK/wire types leaving an adapter |
| `awui-http` | Router (axum), auth/trust gate, SSE, static web, the computers feature (`computers/`) | harness wire shapes |
| `awui-orchestrate` | Delegation records, admission limits, roles, lifecycle | HTTP or harness types |
| `awui-link` | Linked computers: wire contract, TLS pinning, pairing, rpc, discovery | HTTP or harness dependencies |
| `awui-cli`, `awui-serve` | Headless commands; the executable and embeddable server | work before the server is built |
| `awui-tui`, `awui-desktop` | Terminal client; native shell | |
| `awui-rune` | The GUI client (its own cargo workspace and `Cargo.lock`, excluded from the root workspace) | |

Commands (cargo is only on PATH inside the dev shell; run from the repo or worktree root):

- Test a crate: `CARGO_TARGET_DIR=$HOME/.cache/awui-target-<yourpackage> CARGO_INCREMENTAL=0 devenv shell -- cargo test --no-fail-fast -p awui-link -p awui-http`. Test only the crates you touched, never the whole workspace for a small change; a full run is for a merge gate.
- Rune: `cd crates/awui-rune && nix shell nixpkgs#zig nixpkgs#mold -c devenv shell -- cargo test --profile fast` (the terminal engine needs zig). Its `Cargo.lock` is separate: a dependency added to a root crate that Rune uses (for example `awui-link`) must also be locked there.
- Rune headless render: `awui-rune --scene NAME --size 1280x800 --scale 2 --settle --snap OUT.png`; `--tree` prints the layout; scripted interactions live in `crates/awui-rune/scripts/*.json`; scenes are registered in `src/main.rs` (`scenes: &[…]`). Open the PNG. Headless and `--demo` runs keep their preferences in memory, never in the person's `prefs.json`, unless `AWUI_RUNE_STATE` names a folder. The guard: `python3 scripts/rune-align-check.py --binary <built awui-rune>` must report 0 violations.
- A wire shape that crosses to another computer or to the TS server gets a golden fixture (`crates/awui-link/tests/golden/`): change the type, the fixture and the test together.
- Several agents share one machine: always set your own `CARGO_TARGET_DIR` (see the disk rule below), never touch another worktree, and never run the release e2e or a full `cargo test --workspace` unless asked. For the web e2e use `npm run test:e2e:fast` (sharded), never the one-hour serial run.
- Git: use `git -c core.fsmonitor=false …` (status can miss edits otherwise); commit green slices as `type(scope): description`, no `Co-Authored-By` or "Generated with" lines, never `--no-verify`, never commit `.todo/`, `target/`, or `__pycache__`.
- A flaky test is a bug (a race in the code or the test). Loop it 20 times while another build runs, find the race, fix it, and say so; do not rerun until green.

## Rules that must hold

These are product promises (most are in the README). Breaking one is a bug even
if every test passes.

1. **Never edit an existing harness session file.** Forks, handoffs, and seeds
   only *add* new sessions in the harness's own store. In-place Edit/Retry goes
   through the harness itself (`/rewind-to` on Pi/omp, Hermes's own RPC), never
   by rewriting its JSONL. awui keeps no second transcript database for
   ordinary chats; Board rooms (`src/server/boards/`) own only their
   cross-harness portable projection and control records, never a mirror of a
   harness's native stream.
2. **One live writer per session, in this process.** `ChatManager` maps a native
   session to one chat; a second tab or device attaches as another SSE
   subscriber. Never spawn a second child for a session that is already open.
   A Board membership's native session is created and resumed only through the
   Board manager, and one room runs one turn at a time with its bots serial —
   parallel room execution is a later, separately designed feature.
3. **Normalize at the adapter boundary.** SDK and wire types never leave
   `src/server/harness/<name>.ts`; everything else sees `HarnessEvent`,
   `ChatItem`, and `protocol.ts` types. The browser never names a file path
   (transcripts, images, and checkpoints are looked up server-side by id).
4. **Declare capabilities honestly** (`supportsSteer`, `supportsFollowUp`,
   `supportsThinkingLevel`, `supportsCompact`, `supportsExtensions`,
   `supportsInteractiveRequests`, `supportsRename`, `supportsModelSelection`,
   `supportsFork`, `supportsHandoff`, `supportsRewind`, `supportsQueueEdit`,
   `supportsProjectFolders`, `webOnly`). The UIs hide or disable
   what is not declared; gate server routes on them too.
5. **A run is finished only when the harness says it settled** (Pi's
   `agent_settled`, omp's `session_settled`, Hermes's and Claude's equivalents),
   not at a message end. Sends return once accepted; output streams.
6. **Bounded payloads.** Tool output is cut to head and tail (16 KB), args to
   4 KB, diffs to 800 lines / 40 KB, transcripts read as head and tail past 8 MB.
   Anything new that carries harness output gets a bound.
7. **Security model** (`security.ts`, `docs/security.md`): local means loopback
   peer *and* loopback Host *and* no proxy headers. Every new route goes under
   `/api` behind `requireAuth`; validate bodies with a Zod schema from
   `protocol.ts` via `body(schema, req)`; throw `ChatError(status, code, message)`.
   Never read, return, or log harness credentials. No CDNs, no inline script or
   style (strict CSP). Raster images only (an SVG from this origin could run
   script). Git runs through `git.ts` (no `GIT_*` from the environment, no hooks,
   no fsmonitor, no gc); pass `--literal-pathspecs` when paths come from files.
8. **State lives in the state folder** (`$XDG_STATE_HOME/awui`, mode 0700),
   written through `state-file.ts` (`writeJson`: temp file + rename, mode 0600).
   User settings live in `~/.config/awui/` and are edited only through
   `settings.ts`, which checks a save the way startup checks the file.
9. **Runs outlive clients.** Closing a browser or quitting a client never stops a
   run; only an idle chat with no viewers is reaped (its session file stays).

## House style

- **TypeScript is strict** (`strict`, `noUncheckedIndexedAccess`,
  `verbatimModuleSyntax`). Indexing returns `T | undefined`: handle it, or
  assert with `as` only where the index is provably in range.
- **No formatter is configured, and the code is not prettier-shaped.** Lines run
  long (up to ~180 columns) rather than wrap early. Do **not** run prettier or
  any formatter over a file: it rewrites every line and buries the change. Match
  the surrounding code by hand.
- **Comments say why, in plain sentences.** A file header explains the module;
  a comment above a non-obvious line explains the reason (a harness quirk, a
  security reason, a measured trade-off), not what the code literally does.
  Doc comments (`/** … */`) on exported functions and on protocol fields.
- **Names** read as English: `rememberImage`, `runsFromDetails`,
  `snapshotSoon`. Booleans and helpers are short and literal.
- **Small pure modules for logic, thin components for drawing.** Wording,
  parsing, and key handling go in pure functions (`tool-diff.ts`,
  `subagents.ts`, `vendor/tern/src/atui/neat.ts`, `vendor/tern/src/atui/vim.ts`) with unit tests; components
  stay mostly layout.
- **No new runtime dependencies** without a strong reason. The server needs
  only express, helmet, yaml, and zod; the clients add React, react-markdown,
  and remark-gfm (web), and Stencil's `@stencil-hq/tern` SDK with Solid, pinned (the Tern client). The native clients are Rust crates with no npm runtime. Prefer `node:` built-ins.
- **Web UI:** colours are CSS custom properties on `:root`; a base16 theme
  overrides the base tokens and everything else derives from them with
  `color-mix`, so never hard-code a colour. Motion is short and eased out, and
  `prefers-reduced-motion` turns all of it off (a rule at the end of
  `styles/tokens.css`). Browser storage goes through `storage.ts` (`awui.` prefix);
  requests through `api.ts`. Every interactive element works by keyboard and
  has an accessible name: the e2e tests select by role and name.
- **Every interaction gets its motion.** Anything a person can open, fold,
  switch, add, remove, or move animates in the design language, never as an
  instant cut: reuse the existing pieces instead of inventing a new curve.
  A body that opens or folds goes through `Collapse.tsx` (`unfurl` for a
  container, the plain grow for a sentence), and its chevron takes the
  `fold-chevron` class, whose one rule in `motion.css` turns it on `--spring`
  over the same clock (an area sets only which way it points, never a
  transition of its own); a pane opened beside the chat goes through
  `usePane` (hooks.ts: `is-pane-in` on the spring, `is-pane-out` quick, and
  nothing when it loads in place); a menu or a dialog keeps itself mounted
  through its exit (`useLeave`, `useSheetClose`, `.is-leaving`); a sliding
  face glides (`glide()`,
  `--spring-indicator`); a box handed between mounts morphs (`morph.ts`); a
  whole-surface swap is `viewTransition()`; a popover pops from its anchor;
  arriving rows slide in. What you touch lands on `--spring`, what streams in
  is eased out, leaving is quick and never sprung (`styles/motion.css`'s
  header). Reduced motion must still turn it off, and a new token or effect
  is named in `docs/ui.md`. A feature that adds an interaction without its
  motion is unfinished.
- **Every new element wears the design language.** A control, card, row,
  chip, field, pane, or menu added anywhere is styled like its neighbours
  from the first commit, never left with browser defaults or a one-off look:
  reuse the existing classes and components first (`btn`, `icon-btn`,
  `is-on`, the form-card and row of Settings, the cards and chips of the Git
  sheet, `menu-list`), and when something new is needed, build it from the
  tokens (surfaces, hairlines, radii, `--pill-h`, type sizes, `--font-mono`)
  in the area's own `styles/<area>.css`, in light and dark and under a base16
  theme. Check it against the screens around it (`scripts/ui-shot.mjs`)
  before calling it done. An element that looks unthemed or unfinished is a
  bug, even when it works. The steps are docs/ui.md section 0, with its
  table of what to reuse; `tests/unit/ui-guards.test.ts` fails on a token or
  keyframe nothing defines and on any new raw colour or duration.
- **Nothing sits on a container's edge** (DESIGN.md, "Layout rules" and the scale table). A card, panel, menu, dialog, bubble or any element with a border, a fill or
  rounded corners insets *everything* inside it (text, dots, glyphs, nested cards, right-aligned status words) by the
  same padding token as its own header row: 12 px by default, never 0 and never a different number for a nested
  child. A nested block (a run inside a consultation, a row inside a card, a list inside a dialog) goes in a wrapper
  that carries that inset (`px`/`padding` in web CSS and Rune alike), it is not laid out edge to edge because its parent
  "already has padding". Full-bleed children (diff lines, selected-row washes, dividers) are the only exception and
  they say so in a comment. A dot, bullet or icon shares its text's left edge with the lines above and below it.
  Rune and the web must agree: the same card has the same insets on both.
- **Look before you claim it works (every harness, every model)** (DESIGN.md, "The proof a UI change carries"). A UI change is not finished until you have rendered
  it, opened the picture and checked the edges yourself: text or glyphs touching a border, columns that do not line up
  between rows, a right-aligned label crowding the edge, a bullet outside its card, uneven gaps, clipped or ellipsised
  text that has room, controls of different heights in one row, a second copy of a component that already exists.
  Compare against the neighbouring screen, zoomed in (crop to the changed region at 2x), in dark and light. Say what
  you checked in the hand-off. Models without a built-in design prompt (Pi, OpenCode, ACP agents) get no help from the
  harness here: this paragraph is the help. Code that compiles and passes tests can still be ugly; the picture is the test.
  The Rune alignment guard (`scripts/rune-align-check.py`) runs over every scene and must stay clean.
- **Native clients and Tern:** the theme comes from the server's tokens (`theme.ts`); mouse and keyboard both work; new keys go into the palette and the help strings. Tern's source lives in `vendor/tern` and the native clients in `crates/awui-tui` and `crates/awui-rune`.

- **Web and Rune UI changes follow one parity contract.** For a change to either surface, compare the equivalent interaction on the other and keep their behavior, layout and motion in step unless a UI reference says otherwise. Do not simplify a surface because it is native: the approved Rune start-composer/shared-position movement, unified composer, dock transition during the first send, and new-tab animation belong to the shared design vocabulary and should also reach the web once proven. Preserve those deliberate spring transitions; reduced-motion must disable their movement. Change both surfaces with focused tests where both support the behavior, and include screenshots from the same session state in each theme as the hand-off. When an intentional difference remains, record it in `docs/ui.md` and the handback. Compile success alone is not parity proof.
## Review guidance

- **Code graph:** `graphify-out/graph.json`. For callers, dependencies, or the impact of a change, run `graphify query` / `graphify path` before grepping. Rebuild with `graphify extract . --code-only` (local AST, no model) if it is stale. CSS is not in the graph; still search TS, TSX, and CSS callers by hand.

- **Reverse every one-way door.** When reviewing a change, every state
  transition it adds must have an inverse (snooze↔unsnooze, settle↔unsettle,
  pin↔unpin): if a new action can only go one way, flag it as a bug.

### CSS, motion, and measurement
- For each changed class, token, or selector, search TS, TSX, and CSS callers, and check whether a later or more specific rule overrides it, leaves a new token unused, or targets markup that no longer exists.
- If a rule adds or changes `transform`, `scale`, or a transform `transition`, inspect callers that measure those elements with `getBoundingClientRect`, `getClientRects`, or `offsetWidth` / `offsetHeight`.
- `getBoundingClientRect` includes CSS transforms, including a spring or transition that is still running after `:active` is cleared on mouseup. `ResizeObserver` does not see transform-only changes. Say whether a remasurement mid-release can leave `left` or `width` wrong.
- When you add motion on a vendor pseudo-element such as `::-webkit-slider-thumb` or `::-moz-range-thumb`, extend the reduced-motion reset so those thumbs do not keep the animation.
- Prefer a background-relative highlight for gloss. A mix of `--text` can read as a dark band on a light page.

### UI from another model
- Ask for the pictures, not only the diff: the `ui-shot.mjs` PNGs of the new part beside its neighbour (dark, light, phone, base16) and the measured table. No pictures, no review.
- Compare the numbers: a control's height, radius, padding and font size equal its neighbour's (`--pill-h`, `--r-control`) unless the change says why.
- Check the reuse list: every new class or component has a reason nothing in docs/ui.md's "What to reuse" table fit. A second copy of an existing control (a hand-made toggle beside `Switch.tsx`, a menu that is not `menu-list`) is a finding.
- Check the quality floor: text contrast in light and dark, a visible focus ring, keyboard reach, an accessible name, the phone width with no sideways scroll, and reduced motion turning its motion off.
- Name a finding by the token or component to use, so a smaller model can act on it without guessing.

### Tests and docs for UI motion
- Assert the user-visible result, not an implementation string, class name, or token.
- In e2e tests, assert the visible layout or state (pill `left` / `width`, hover tint, reduced motion), and do not lock in a known bug.
- When you add a token or a visible motion effect, name it in `docs/ui.md` in the same commit.

## Testing

- **Fake harnesses are the main tool.** `FakeAdapter` (`src/server/harness/fake.ts`)
  answers deterministic scripts chosen by words in the prompt: `tool`, `big`,
  `ask`, `twice`, `quiz`, `described`, `formquestion` (omp 19.1's whole HTML form: a checkbox group, text, and a bounded number), `edit`, `showcase` (one call of every tool
  kind, an MCP-like one with JSON arguments and result among them), `subagents` (a parallel pi-subagents run with live progress and
  transcripts; with `long`, each agent runs four times as long, to look while it runs), `evalagents` (an omp eval cell spawning two agents, live rows and `yield` answers), `evalcells` (three omp eval cells: a titled commit draft, an untitled one showing hunks and committing, a failed browser one), `recall`, `todo`, `bloat`, `slow` (many small chunks, to act
  mid-run; `slow and long` runs twice as long), `fail`, `planned` (an ExitPlanMode plan), `ratelimit` (a stop on a
  usage limit), `silent` (an empty answer, for a quiet routine run) and `quietrun`
  (an answer that begins QUIET), `wait` (a provider wait on the harness's status line; `wait long` holds it six seconds),
  `interleaved` (a reply, a command, then the answer), `ticking` (a command
  whose output arrives a line at a time), `buildprogress` (a cargo bar redrawn in place, then a Bun run that never says its total), `toolchain` (three calls in one live card, with the last one at its tail),
  `afterreply` (the answer, then a tool call after it), `unfinished` (a call whose result never comes: the run
  settles with it open), `halfdone` (a command that has streamed some output and waits for a stop), `jobend` (two background commands reporting their end between calls, one failed, and a plain warning), `brieffail` / `briefslow` / `briefask` / `brieflong` (in a chat that is handed off with a model-written briefing: the writer errors, never answers until stopped, stops to ask for an approval, or writes 40 000 characters), `prfail` / `prshape` (in a chat whose pull request the GitHub panel has its agent write: the writer errors, or answers without the TITLE/BODY shape), `stopstuck` (a call left open and a stop the harness
  takes but never settles), `midcompact` (compact inside a run, then carry on), `/compact slow` (a compaction held three seconds, to act while it runs),
  `contended` (refuse a prompt while a run is going), `testrun` (a command
  printing a Vitest summary with one failure), `toolfail` (a command call that
  errors), `oddresult` (a command whose result no built-in reader knows, for the tool-card reader, whose own prompt the fake answers), `longlog` (a command printing forty lines, past a framed call's cap), `imagecall` (a read of a picture, its result an image block), `manycalls`
  (twelve quick reads, a run long enough to fold),
  `widethought` (two calls with narrated thinking between, a code line in it
  far wider than the column), `codethought` (a thought whose first line carries inline code, for the folded preview's chips), `codemode` (a Pi codemode script sent as Pi's own events through the Pi normalizer: four inner calls, one failed and one cut off, a console log and two returned values), `tailthought` (a call, then a thought as the run's
  last word, so the card's tail is a collapsed thought row), `moaref` (a MoA turn's reference advice as
  Markdown folds, with the fan-out on the status line), `delegate` (delegate a
  task through the real orchestration endpoint, then wait for it: a child chat
  appears; with `slow`, the child runs on, so a panel's Cancel has a live row),
  `unsafe` (a real write to `unsafe-outside.ts` in the project root, which a
  delegated child's write scope refuses; with `edit`, the tracked in-scope
  edit beside it), and the Board scenarios
  `consult` (a valid control document on the first invocation, a plain answer
  once its consultation result comes back), `consult-bad`, `consult-unknown`,
  `consult-self`, `consult-dup` (malformed, off-allowlist, self, repeated),
  `consult-slow`, `consult-fail`, `consult-ask` (an approval raised inside a
  consultant), `roomtwice` (distinguishable output per member), `roomwork` (a thought, a rendered page, a read and a command before the reply), `priced`
  (every call priced, so a turn's spend can be told from the running total), `usagevary`
  (different token counts, one call unpriced), and `coldcache` (a 260k-token session whose
  prompt cache expired half an hour ago, for the composer's cold-resume hint), and `nextup` (the run suggests the
  next prompt; `nextup long` a long one). Add a word there when a
  feature needs a new scenario,
  rather than mocking deeper.
- **herdr** is a stand-in socket (`tests/helpers/fake-herdr.ts`): unit tests give
  `makeTestApp({ herdr })` their own; the e2e server asks one whose panes are the
  `agents.json` in `$AWUI_E2E_HERDR` (calls land in `calls.jsonl`); the Tern test
  server runs with `AWUI_HERDR=0`. Never point a test at the developer's herdr.
- **Scripted CLIs** (`tests/fixtures/fake-omp.mjs`, `fake-hermes.mjs`,
  `fake-claude.mjs`, `fake-codex.mjs`, `fake-opencode.mjs`, `fake-grok.mjs`, `fake-dsh.mjs`, `fake-hermes-attach.mjs`, `fake-hermes-gateway.mjs`, `fake-acp.mjs`) speak each harness's real wire protocol
  (OpenCode's is an HTTP server with OpenCode 2's routes and event stream, including the runtime
  MCP add/remove routes and its last-match-wins session permission rules, and it keeps its own pid
  in the state file so a test can end it and watch a chat register again; DSH's writes
  v4 concatenated-zstd session logs). Adapter changes
  get a test against one of them; record new frames from the real CLI rather
  than inventing them.
- **Unit tests** build a real server with `makeTestApp()` (tests/helpers/app.ts)
  and drive it with supertest and SSE; they never touch the developer's config
  (`AWUI_CONFIG_DIR=""`, temp state folders).
- **e2e** runs one worker against one server; tests share it, so a test must not
  depend on another's sessions, and long ones get their own project folder or
  chat. Select by role and accessible name, not CSS classes, where you can.
- **Real data checks.** When parsing a harness's files or events, check the
  parser against real sessions on the machine (`~/.pi/agent/sessions`,
  `~/.omp/agent/sessions`, `~/.claude/projects`, `~/.dsh/sessions`) with a
  throwaway script, read only. Never open the session the current agent is itself running in.
- **Screenshots** for visual work: `node scripts/ui-shot.mjs` for one element
  and its controls' sizes against a sandbox server (docs/ui.md, sections 4–5);
  `AWUI_SCREENSHOTS=<dir> npx playwright test screenshots` writes frames; for the native TUI, render frames in `crates/awui-tui` and read
  them; for the Tern client, run a headless `tern serve --control <port>` (in
  tmux) and drive it in real time with `tern ctl --control <port> run|type|key|shot`
  (a `tern shot` scenario's `wait` is virtual time, too short for the server's
  replies; ctl's Ctrl chords arrive as ⌘, which the client reads as Ctrl).
  Delete throwaway specs before committing.
- A flaky test is a bug to find (a race in the code or the test), not something
  to retry until green.

## Environment

- **Node ≥ 22.19 and npm; Bun ≥ 1.3.14 for the terminal clients from source** (the compiled binary carries them). On the maintainer's NixOS
  machine every tool comes from the system configuration (`~/dotfiles/NixOS`).
  Do not install anything globally or imperatively (`npm -g`, `pip install`,
  ad-hoc venvs). If something is missing, use it temporarily with
  `nix shell nixpkgs#<pkg>` and say what should be added to the dotfiles.
- **Playwright's browsers come from nixpkgs** through `PLAYWRIGHT_BROWSERS_PATH`,
  and `@playwright/test` is pinned to the `playwright-driver` in `devenv.lock`: run
  browser tests inside `devenv shell`.
  Never run `npx playwright install`.
- **A real awui server may be running** on 127.0.0.1:4783 as a systemd user
  unit, with live chats in it. Tests use other ports (e2e 4791; unit tests pick
  free ones). Do not stop or restart it without checking for live chats
  (`GET /api/sessions`, entries with a `liveChatId`) and asking.
- **Keep at least 15 GB free** (a full disk stops every agent mid-run with SQLITE_FULL and loses a night's work).
  Each delegate builds in its own `CARGO_TARGET_DIR=~/.cache/awui-target-<package>` (10 GB and up each). When a
  package merges, remove its worktree, its branch and its target dir in the same step; never leave detached check
  worktrees behind. Check `df -h /` before starting a build, and when less than 15 GB is free (go by the size, not
  the percentage: disks differ) run `scripts/disk-cleanup.sh` (a dry run; `--apply` deletes merged clean worktrees and stale target dirs, `--hard` also
  the shared release target). A scheduled task in T3 Code runs the same check every few hours.
- **Long jobs** (the e2e suite, a real-harness probe) go in a named `tmux`
  session so a human can watch (`tmux attach -r -t <name>`), and are torn down
  when they finish: no tmux session, no leftover harness process, no busy port.
- When probing a real harness, use a scratch project folder and a scratch
  session directory where the harness allows one, and the cheapest model.

## Making common changes

**A new route.** Add the request schema to `protocol.ts`, the route to
`app.ts` under `/api` (after `requireAuth`), throw `ChatError` for failures, and
a supertest case in `tests/unit`. If a remote device must not be able to do it,
say why in the route's comment and test the 401/403.

**A new harness.** Follow [docs/harnesses.md](docs/harnesses.md): which
existing adapter to copy for the agent's transport, the `HarnessAdapter` /
`LiveChat` contract (`src/server/harness/types.ts`), what each capability turns
on, the full list of files a new harness touches (registry, config, README,
tests), and the pitfalls earlier harnesses hit. Clients need no code for a new
harness: they draw what the adapter declares (the native clients' optional marks
and spinners aside).

**A new tool rendering.** Tool calls arrive as `ToolItem` (category from
`toolCategory()`, or from the adapter's own `toolKind` when it states one).
Structured extras (a diff, subagent runs) are put on the item server-side: an
adapter states what its result says as `facts` (exitCode, diff, plan, todos,
jobs) on `tool_end`, and the fold reads those first, falling back to
shape-sniffing `details` for what no adapter states yet. The web (`ToolBody.tsx`,
`Conversation.tsx`) and Tern (`vendor/tern/src/atui/neat.ts`, `vendor/tern/src/tern/view.ts`) only draw them. A
result's output facts (a test tally, a compiler error) come from
`shared/output-facts.ts`, once per settled call, and their `candidates` are the
proposals a later decision may choose among. Handle the live path (chat.ts) and
history (`historyToItems`) both.

**A new setting.** Add it to `user-config.ts` (schema), `config.ts` (effective
value), `settings.ts` (read/write, and whether it needs a restart),
`SettingsDialog.tsx`, `config.example.yml`, and `docs/configuration.md`.

**A UI change** (any model; a smaller one most of all). Read [DESIGN.md](DESIGN.md) first (the scale and the component to copy). Follow
[docs/ui.md](docs/ui.md) section 0 in order and show your work in the
handback:
1. The neighbour screen it sits beside, and the components, classes and
   tokens it reuses (docs/ui.md's "What to reuse" table). A new class or
   component comes with one sentence on why nothing there fits.
2. Tokens only. `npx vitest run tests/unit/ui-guards.test.ts` passes, and
   no count in it went up.
3. `scripts/ui-shot.mjs` PNGs of the new part and its neighbour in dark,
   `--light`, `--phone`, and a base16 scheme, opened and looked at, and the
   measured heights, radii, padding and fonts equal to the neighbour's.
4. An e2e test that drives it by role and name.
5. For work by a smaller or cheaper model, a stronger reviewer (a delegate,
   a second opinion, or the `ui-design-council` skill) has seen those PNGs
   and found nothing to fix (Review guidance, "UI from another model").
When you brief a delegate on UI work (a Pi, OpenCode or ACP model brings no design prompt of its own), paste into its brief: the sibling screen to copy and its measured numbers, DESIGN.md's "proof a UI change carries" four items, and the guard commands for its surface (`ui-guards`, `scripts/rune-align-check.py`). Open its pictures yourself before merging; no pictures, no merge.
Do not invent: a token, a colour, a radius, a curve, or a component that
the table already has. Do not stop at "it works": a control with browser
defaults, a size one pixel off its neighbours, or a missing motion is
unfinished.

**Tern client features.** The vendored client (`vendor/tern`) is a frozen contract with its own package: state and server calls under `vendor/tern/src/atui/state.ts`, the surface under `vendor/tern/src/tern/`, pure logic in a module with a unit test, and a `tests/atui` case that drives it against the stand-in Tern. Build first, then `npm run test:tern`. Native client features live in `crates/awui-tui` and `crates/awui-rune` and are tested in Rust.

## Commits and docs

- **Atomic commits, one topic each**: a feature, a fix, a refactor, a docs
  change. Stage per topic and check `git diff --cached` before committing. Each
  commit builds and passes on its own.
- **The subject is `type(scope): description`**: lowercase, imperative, no
  trailing period, about 72 characters at most. The type says what kind of
  change it is:
  - `feat`: a new capability someone can use (a feature, a setting, a route,
    a harness). `feat(web): add a sticky prompt bar`
  - `fix`: something broken now works. `fix(server): remove a half-written upload`
  - `refactor`: a change of shape with no change of behaviour.
    `refactor(web): split App.tsx's palette into a hook`
  - `perf`: the same behaviour, faster or lighter.
    `perf(server): keep only the newest snapshot in a chat's event log`
  - `test`: tests only. `test(e2e): hover a tab before looking for its close button`
  - `docs`: README, AGENTS.md, docs/ only. `docs: describe the density tokens`
  - `chore`: maintenance with no behaviour change (dependency bumps, build
    scripts, CI). `chore: bump @playwright/test to 1.56`

  The scope is the part it changes: `web`, `tui`, `rune`, `tern`, `server`, a
  harness (`pi`, `omp`, `hermes`, `claude`, `opencode`, `grok`, `dsh`, `awui`), or a
  narrower area when that reads better (`composer`, `sidebar`, `tabs`,
  `security`, `doctor`, `e2e`). Leave it out (`docs: …`) when the change is
  not about one part. Tests and docs that ship with a change go in its commit
  under its type: a `feat` carries its own tests and README lines.

  The body says what changed and why, wrapped at ~76 columns; it can be left
  out when the subject says it all. Older commits use present-tense sentences
  ("Checkpoint restore takes file names literally"); new ones use this form.
- **Update the docs in the same commit** as the behaviour they describe
  (features in `docs/usage.md`, terminal-client keys in `docs/terminal.md`, routes and
  limits in `docs/security.md`, tests in `docs/testing.md`; the README keeps
  only the pitch, install, and a docs index).
- Never commit `.todo/`, `dist/`, `test-results/`, secrets, or exported session
  transcripts.
- **Markdown notes go in `.todo/`, never in a commit.** Plans, goals, parity
  ledgers, research, audits, layout maps, spike write-ups, and any report an
  agent or a delegate writes are working notes: write them under `.todo/`
  (gitignored; the Rust port's plan and ledger live in `.todo/notes/`) and do
  not commit them. `docs/` takes only what is actually documentation: a page
  a person reads to install, configure, use, or develop awui as it is now
  (`README.md`, this file, and `docs/*.md`). A plan, a comparison, research,
  or a note about work in progress is not documentation, however useful, and
  stays in `.todo/`.
