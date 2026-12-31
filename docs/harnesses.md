# Adding or fixing a harness

How to give awui a new coding agent ("add support for <agent>"), or repair an
existing one, without breaking the promises in AGENTS.md. A harness is an
agent CLI that awui drives: the agent stays the source of truth for its models,
login, settings, and session files; awui only starts it, translates its events,
and draws them.

Everything harness-specific lives in `src/server/harness/<id>.ts`. The web UI,
the native clients, and Tern need no code for a new harness: they draw what the
adapter declares (name, colour, capabilities, setup command) in
`/api/bootstrap`. The exceptions are the native clients' optional marks and spinner tables
(section 4) and the built-in Awui harness, which has no project folder. If a
change seems to need `harnessId === "<id>"` in a client, it belongs on the
adapter instead.

Board rooms (`src/server/boards/`) consume this same contract: a bot is any
registered adapter driven through the ChatManager, its chat marked as
internally owned so ordinary surfaces keep its sessions out. A new harness
needs no Board work; native custom instructions or consult tools, if ever
added, would be optional capabilities an adapter declares.

## 1. Find out how the agent talks

Before writing code, run the real CLI in a scratch project (tmux, cheapest
model, torn down afterwards; never the session you are running in) and answer:

- **How is it driven?** JSON lines over stdio, ACP, an HTTP server, a daemon
  that owns its home? Which flags start that mode, and which ones must awui
  never pass (auto-approve, a shared leader, an auto-updater)?
- **Where are its sessions?** The directory, the file format, how a session id
  maps to a file, and whether a session belongs to a project folder.
- **What does a turn look like on the wire?** Record real frames for: a plain
  reply, a thought, a tool call and its result, an edit (does the result carry a
  diff?), an approval request, a cancelled run, an error, and the frame that
  says the run *settled*. Note the installed version next to them.
- **How strict is it?** Send it an unknown field. Hermes 0.22.2 refuses any key
  its contract does not declare, which is how one extra field broke every resume.

Then pick the adapter to copy, by transport:

| The agent speaks | Copy | Notes |
|---|---|---|
| ACP (Agent Client Protocol) over stdio | `grok.ts` + `grok-transcript.ts` | The generic path. ACP has no steer or follow-up: declare both false. An app that replays no history (DSH) also needs a reader for its own session files: see `dsh.ts` + `dsh-transcript.ts`. |
| ACP over stdio, with nothing awui-specific | `acp.ts` + `acp-updates.ts` | **No code at all**: a `harnesses.acp` entry in `config.yml` registers an adapter (`AcpAdapter`) under its own id. See [Any ACP agent](#any-acp-agent-from-config). |
| Its own JSON lines over stdio, one child per chat | `pi.ts` (rpc mode), `claude.ts` (stream-json) | `omp.ts` is a Pi fork that strips Pi's `PI_*` variables from its child. |
| One HTTP server shared by every chat | `opencode.ts` + `opencode-server.ts` + `opencode-messages.ts` | Start the server once, route its event stream by session. |
| A gateway process that owns its home | `hermes.ts` + `hermes-gateway.ts` + `hermes-canonical.ts` | Attach to the owner; the stdio child is only the fallback. |

## Any ACP agent from config

An app awui has no adapter for still works when it speaks ACP over stdio:
Gemini CLI (`gemini --acp`), Qwen Code, Goose, Cline, Kimi CLI, anything from the
[ACP Registry](https://agentclientprotocol.com/get-started/registry), or your own
client. One `harnesses.acp` entry registers an adapter
(`src/server/harness/acp.ts`, on the shared client in `acp-client.ts` and the
fold in `acp-updates.ts`); nothing is installed, and no session files are read
or written:

```yaml
harnesses:
  acp:
    - id: gemini                      # a slug, unique, not a built-in harness id
      name: Gemini CLI               # what the menus call it; the id when omitted
      command: gemini                 # `~/` is expanded; the rest is the user's PATH
      args: [--acp]
      env:                            # extra environment for the child; values are never read back
        GEMINI_API_KEY: ...
      auth_method: oauth-personal     # optional: the id this agent advertises, never a secret
```

The agent's own login, models, and files stay its own: awui reads no credential
and starts no sign-in except an `authenticate` call with the method you named.

**What is detected, and from where.** `initialize` says whether a session can be
resumed (`loadSession`, or `resume` under `sessionCapabilities`), whether a
prompt may carry images, whether the agent takes MCP servers over HTTP, and which
auth methods it offers. The session's `configOptions` say whether it lists models
and reasoning levels, so those pills appear only after a chat has seen the
table (ACP's handshake does not carry them); the model list is per session, so a
brand-new workspace shows no picker until its first chat opens. `session/update`
gives text and thought chunks, tool calls with their own `kind`, `locations`,
`content` (including a `diff`), a `plan` and identified `plan_update`s (the status
stack's checklist; a markdown plan is a notice; `plan_removed` empties it),
`subagent_update`s (joined to the delegation call's card as its runs), `session_info_update`
(a title), `usage_update` (the context ring's own figure), `available_commands_update`
(the `/` menu) and `config_option_update` (a switched model or effort).
`session/request_permission` becomes the usual approval card, with the agent's own
option names and ids.

The Settings dialog's known-agent catalogue is a dated static list in
`src/shared/acp-presets.ts`. Its entries point to the official ACP or CLI
documentation. Review the snapshot before adding or updating an entry,
including its command and optional environment names. Beside it, the dialog's
**Add an ACP agent** list may show the ACP Registry: `src/server/acp-registry.ts`
keeps one copy in the state folder (24 h), normalises each entry into this
server's platform's command, and proxies only the registry's own CDN icons
through a sanitiser; when the CDN cannot be reached the static list above is
the whole catalogue. `docs/configuration.md` states the route and its rules.

`src/shared/acp-command.ts` supplies the custom-command form. It supports
quote grouping and literal escapes, without shell expansion, pipelines or
variable assignment. It also keeps slugs out of the built-in harness ids.

**What is not there.** ACP has no steer, follow-up, rename, compact, or rewind, and
awui does not invent them: those buttons stay off. Usage across chats has no rows,
`supportsResumeCommand` is off (awui does not know the agent's own resume
syntax), and a delegated subagent's transcript is not openable.

**Modes.** When a session answers with a `modes` table (ACP `SessionModeState`),
its modes are the permission pill: `session/set_mode` switches, the agent's own
`current_mode_update` is read against the same table, and the capability turns on
only from a chat that saw the table (the handshake alone does not). A session
without modes shows no pill.

**Listing.** When the agent advertises `sessionCapabilities.list`, the sidebar's
picker and Recent read `session/list` (paginated, walked to the end; the
project filter is applied client-side). The walk runs a short-lived child that
only shakes hands and lists — no session is opened — and an agent that did not
advertise the capability lists nothing, rather than being asked anyway. A failed
walk is an empty list: a stuck agent must not take the sidebar down with it.

**Resume.** A session resumes through `session/load` when the agent advertises
`loadSession` (its replayed updates become the chat's history) or through
`session/resume` when it advertises only that (the chat continues with no visible
transcript, because the agent replays nothing — the chat shows one line saying so,
so an empty transcript is never read as lost work). An agent that advertises neither
refuses the resume with a reason, rather than starting a silent second session.

**Limits.** At most 16 entries; each id is a lowercase slug and may not take a
built-in harness's id; an entry may override at most 64 arguments and 64
environment variables. `AWUI_HARNESSES` selects an ACP agent by its id too, so
`AWUI_HARNESSES=fake,gemini` brings up exactly those two. Every payload is bounded
like the rest of awui (tool output to 16 KB, args to 4 KB, diffs to 800 lines /
40 KB), and an update kind this client does not know is noted once per chat and
never crashes it. The Settings dialog's **ACP agents** section adds, removes, and tests entries; Test also opens a session with no MCP servers and sends no prompt, to prove the agent is usable before adding or enabling it, and reports an advertised sign-in method when the agent requires authentication. The probe child is closed afterwards; ordinary discovery still runs only the initialize handshake. A save applies the list live when every changed entry is idle (`registry.syncAcpAgents` adds, replaces, or drops it; a busy entry — a chat of its is open — keeps its old adapter and the save stays restart-pending instead of shutting a live writer down). Both operations are local-only: commands and environments are programs the server runs, as for a built-in launch. Executable detection answers only booleans, never a path, and starts no program.

Each saved entry can have an **Agent icon** for the harness selectors. The browser center-crops raster files and fits SVGs into a local 64 × 64 PNG (up to 8 MiB input, at most 64 KiB saved); it posts only that raster, not active SVG markup. Icons live in `$XDG_STATE_HOME/awui/harness-marks/<id>.png` (0600), and change/remove routes (`PUT`/`DELETE /api/settings/harness-marks/:id`) require `settings.manage` and an id already in the saved ACP list — a name never becomes a program or path. Reads require `chat.read` and serve PNG with `nosniff`; a content hash in the advertised URL refreshes a replacement. Nothing fetches an icon registry/CDN at runtime, and the icon does not imply the agent is installed or available.

## 2. The contract (`src/server/harness/types.ts`)

`HarnessAdapter` is the harness; `LiveChat` is one open session. Read the doc
comments there: they are the specification. In short:

**HarnessAdapter, required:** `id`, `displayName`, `cliCommand`,
`capabilities`, `discover()` (available? version, warnings; never paths or
secrets in `reason`), `workspaceProblem(cwd)`, `resolveAgentDir()`,
`resolveSessionDir(cwd)`, `listModels`, `listThinkingLevels`, `listSessions(cwd)`
(the sidebar), `listRecentSessions(limit)`, `forkSession`, `seedChat` (handoff),
`openChat({ cwd, resumeNativeId? })`, `shutdown()`.

**HarnessAdapter, optional** (each one lights up a feature when present):

| Member | Gives |
|---|---|
| `accent` | Its colour, one of `HARNESS_ACCENTS`; otherwise the registry picks a free one. |
| `setupCommand` | The command the "No models are available" banner tells you to run (`grok login`). |
| `readTranscript` | Resume without waiting: the chat shows from the file while the harness starts. |
| `readEarlier` | For a harness whose transcript starts at its last compaction (the notice there says `earlier`): what the session holds from before it, for **Show earlier conversation** and for handoffs. |
| `resumeCommand` | "Copy resume command" (with `supportsResumeCommand`). |
| `readUsage` | The chat's calls in Usage across chats. |
| `usageLimits` | Subscription limits in the sidebar's Usage row. |
| `subagentTranscriptFile`, `subagentTranscript` | Opening a subagent's own transcript. |

**LiveChat:** `nativeId` (see the pitfall below), `subscribe`, `history`,
`getConfig`, `getContextUsage`, `getUsage`, `getTodos`, `listCommands`,
`prompt`, `steer`, `followUp`, `abort`, `setConfig`, `refreshModels`, `rename`,
`compact`, `answer`, `dispose`; `rewind` and `replaceQueue` only with their
capabilities.

**LiveChat `canPark(cwd)` (optional idle-resume opt-in):** when the server
releases an idle chat's child while the chat, its id and transcript stay open,
the chat asks the bound LiveChat this check first. Absent means false: an
adapter opts in, never a CLI resume capability or a name check. Return true only
when a prompt-free durable resume exists: the saved session is this folder's,
no turn/compaction/queue/request/job/subagent is in the child, and a wake can
reopen it and restore accepted settings. Default opt-ins in this server: Pi,
omp, DSH, stdio Codex, owned OpenCode, the test FakeAdapter; Claude stays warm
(its permission mode is process-scoped) and Hermes, Grok, ACP and Awui stay out.
A failed check refuses parking. `DeferredLiveChat` forwards the check once its
real harness is ready. A parked shell keeps its id, cursor, stream, suggestions
and cached commands/config; wake rechecks the workspace and external lease,
restores unsent settings, rotates tool tokens and refuses a changed session.

**Events** (`HarnessEvent`): translate the agent's frames into these and
nothing else. The order the reducer (`chats/chat.ts`) expects:

```
session(nativeId)                     as soon as the harness names its session
busy                                  a run started
assistant_start → assistant_delta* → assistant_end   per model message (text and thinking)
tool_start → tool_update* → tool_end  per tool call; send tool_start as soon as the model begins the
                                      call and again, same id, as its arguments arrive: the row is
                                      updated in place. facts carry the result's own say
                                      (exitCode, diff, plan, todos, jobs) and toolKind what the
                                      harness calls it; details remain the fallback for anything
                                      not yet normalized
request / request_cancelled           approvals and questions (answered through LiveChat.answer)
config, title, queue, notice, extension_status, limits, compacting   whenever they change
settled                               only when the agent says the run is over
fatal                                 the child died or the session cannot continue
```

## Where awui's own tools are injected

Beyond the agent's own tools, awui gives some chats two families of its own: `render_html`
(publish a page into the chat) and the orchestration tools (`delegate_task`, `task_status`,
`task_cancel`, `thread_send`, `thread_read`, `thread_wait`, `list_profiles`). Neither is
defined twice: the tool catalogue is `src/server/orchestration/tools.ts` (orchestration) and
`src/shared/render-tools.ts` (render). The render catalogue is served at `GET /api/render/tools`
and every Pi/omp extension or MCP bridge call forwards to `POST /api/render/call`, where the
server validates the shared schemas, stores the page and builds the marker line; the files in
`extensions/` only forward calls. A child reaches them by the transport its harness has:

The native server runs both stdio servers itself, as `awui render` and `awui mcp` (`tool_launch.rs`), so no chat needs Node
for awui's tools. The `.mjs` files named below are the Node reference server's.

| Transport | Harnesses | What awui adds to the spawn |
|---|---|---|
| `-e` extension | Pi, omp (and the awui harness: `eval_python` beside `render_html` as standard, plus the orchestration tools, narrowed to the read-only allowlist) | `orchestrateExtensionArgs(toolEnv)` / `renderHtmlExtensionArgs()`, resolved by `harness/render-extension.ts` (the binary's materialized copy, else the repo's `extensions/` file) |
| stdio MCP server | Claude Code, Codex, DeepSeek Harness (only for `render_html`, or for the orchestration tools on a DSH build that does not advertise `mcpCapabilities.http`) | `awui` (`extensions/render-html-mcp.mjs`) and, when they cannot connect over HTTP, `awui-orchestrate` (`extensions/orchestrate-mcp.mjs`): a Claude Code `--mcp-config` object, a Codex `-c mcp_servers.*`, a DSH `mcpServers` entry. Claude Code also gets their `mcp__<server>__<tool>` names and `ToolSearch` in `--allowedTools`, and runs with its tool search forced on (`ENABLE_TOOL_SEARCH=true`), so those schemas are deferred and loaded on demand. The CLI's `CLAUDE_CODE_ENTRYPOINT` is set to `awui` by default, and removed only when config.yml's `claude.entrypoint` opts out (see [configuration](configuration.md)). An inherited value is always dropped first |
| HTTP MCP server | Claude Code, Codex, DeepSeek Harness | the orchestration tools, served by awui itself at `POST /api/orchestration/mcp`: a `{"type":"http"}` server in Claude Code's `--mcp-config` with `Authorization: Bearer ${AWUI_ORCH_TOKEN}` (the CLI expands that reference from the child's environment), `mcp_servers.awui-orchestrate.url` + `bearer_token_env_var` on Codex's command line, and an ACP `mcpServers` entry with `type: "http"` for DSH when its handshake advertises `mcpCapabilities.http`. No child process, and no file for the user to edit: every one of the three is wired per chat, from what the adapter already passes |
| ACP `mcpServers` | Grok Build | the same two servers as stdio entries on `session/new` **and** `session/load` (`GrokAdapter.mcpServers()`), each `{ type: "stdio", name, command, args, env: [{ name, value }] }` with a real Node from `nodeForMcpServers()` (a compiled awui is Bun). They load beside the user's own servers, per session; nothing is written to `~/.grok`, and no config file or plugin is used. Grok names an MCP tool `<server>__<tool>` (no `mcp__` prefix) and may route the call through its `use_tool` dispatcher naming that key; `grok-transcript.ts` renames awui's own servers' calls to `mcp__<server>__<tool>`, the spelling `render-token.ts` and `shared/tool-row.ts` read, and shows the call's own arguments. A render result's `awui-html-render:` line becomes the page card, so `supportsHtmlRender` is declared. An MCP call raises its own approval card, like any other tool. A server still handshaking when the first prompt goes out is missing from that turn's catalog |
| runtime MCP registration | OpenCode | two servers registered on its own shared server, one pair per chat, and taken off again when the chat closes: `awui-r-<id>` (`extensions/render-html-mcp.mjs`) and `awui-o-<id>` (`extensions/orchestrate-mcp.mjs`), each a `local` entry whose command is a Node running that bridge with the chat's two variables. Nothing is written to the user's OpenCode config (the user's own MCP servers keep loading), and because every OpenCode chat in one project shares that server and so one MCP set, each chat's session also carries permission rules: deny `awui-*`, then allow its own two, where the last match wins |
| one entry in the harness's own config | Hermes | `awui mcp`, the same stdio bridge (`extensions/orchestrate-mcp.mjs`) run from awui's own binary, added once by the user through Hermes's own CLI (`hermes mcp add awui --command <awui> --env 'AWUI_ORCH_URL=${AWUI_ORCH_URL}' 'AWUI_ORCH_TOKEN=${AWUI_ORCH_TOKEN}' --args mcp`, printed by `awui setup mcp`). Hermes mounts MCP servers only from its config, and one gateway owns its whole profile, so awui cannot hand a single chat its two variables there yet: the entry sits inert (`initialize`, an empty `tools/list`, `ping`) until that changes, and no Hermes chat has awui's tools per chat today |

Each family is injected only when the chat was given its own two variables (`AWUI_RENDER_URL`/
`AWUI_RENDER_TOKEN`, `AWUI_ORCH_URL`/`AWUI_ORCH_TOKEN`), which `ChatManager` mints per chat
and never for a Board-owned chat; a read-only harness (Awui) gets the orchestration token, served
only the read-only allowlist (its write and exec tools stay denied). So the gate is the token, not the
harness: a new adapter needs no code to have the tools withheld, and its own `-e`/MCP wiring
is what arms them. `harness/render-token.ts` holds the MCP names (from the catalogue) so an
allow list cannot drift from what is served, and `crates/awui-serve/build.rs`'s extension
list is what the compiled binary carries. OpenCode's names have a scheme of their own
(`src/shared/awui-mcp.ts`): OpenCode exposes a registered server's tool as
`<sanitized server>_<sanitized tool>`, so a chat's servers are `awui-r-<id>` and `awui-o-<id>`,
where the id is a hash of that chat's two tokens (a name becomes part of every tool name sent to
the model, so it never holds the token itself) and the whole name stays under OpenCode's
64-character limit. Its bridges are registered with `codemode: false`, so their tools are
tools, not entries inside Code Mode's `execute`. Because one server holds every OpenCode chat of a
project, each session is scoped: deny `awui-*`, then allow its own pair, last match wins, rewritten
before a turn whenever a later rule (an "always" answer's broad allow) has landed in front of it. A
session awui did not open — a child session its own task tool creates, or one another client of its
server makes — is scoped too, with its parent chat's pair or the bare deny: OpenCode 2.2.7 allows
every tool in a session with no rule, and a child copies its parent's rules when it is created. These
are OpenCode's experimental routes, checked against OpenCode 2.2.7; an OpenCode without them costs
only the tools — the chat runs on, and the server says why once, without a token. Handoff seeding uses OpenCode 2.6.7's `POST /api/experimental/session/import` when `/openapi.json` lists `experimental.session.import` (checked once per server process); without it, or when the import answers 4xx, `seedChat` throws the handoff's unsupported marker and the handoff route sends its numbered prompt record instead. `supportsHandoff` is declared true because that route exists at runtime, and a seeded session is opened like any resumed chat without running a turn.

Those six names are the only per-chat values a child gets (the render pair, the orchestration
pair, and `AWUI_RENDER_TOOLS_FILE` / `AWUI_ORCH_TOOLS_FILE`, the catalogue paths the Pi/omp
extensions read synchronously at load). The server writes `<state>/render/tools.json` before
the spawn and passes its path as `AWUI_RENDER_TOOLS_FILE`; `AWUI_RENDER_URL` is the `/api/render`
base the extension and MCP bridge append `/call` and `/tools` to. Every adapter strips them
from an env it inherits and applies its own raw `toolEnv`
(`applyPerChatToolEnv` in `platform-win.ts`), and `spawnHarness` repeats the rule on both
platforms, so a server started from a shell that carries another chat's token never hands it to
a child and a `.envrc` cannot add one.

### What the user has to do, per harness

`awui setup mcp` prints this (read-only; `--json` for scripts), and `awui doctor` carries a
one-line verdict:

| State | Harnesses | What it means |
|---|---|---|
| **Automatic** | Pi, omp, Claude Code, Codex, DeepSeek Harness, Grok Build, OpenCode — and the awui harness, which is read-only and gets `render_html` and `eval_python` instead | the adapter hands the chat its server as the chat starts; the user configures nothing, and no harness file is read or written |
| **One-time setup** | Hermes | one entry in Hermes's own config, made through Hermes's own CLI; `awui setup mcp --apply` runs that command after asking, and an entry already there is never overwritten. With `--json` stdout carries the report alone (a step's own lines and its question go to stderr), so a script can read it It is inert outside awui, and — as the table above says — not yet wired per chat |
| **Not available** | — | nothing today: every other adapter wires its own transport |

A harness that is not installed is reported as such and gets no instruction. The entry names
`awui mcp` (`src/server/mcp-bridge.ts`): from a checkout that is the repo's
`extensions/orchestrate-mcp.mjs`, and in the binary its embedded source, so the one definition
stays the file every other harness's MCP wiring already runs. Outside an awui chat it answers
`initialize`, an empty `tools/list`, and `ping`, so a harness never reports it as a broken server.

An MCP server awui hands a harness must arrive per chat, through the command line, the
environment, or the session parameters the adapter already controls — never by awui writing to the
user's own harness config (`~/.claude.json`, `~/.codex/config.toml`, `opencode.json`, …). The one
exception is the entry only the user can make, with that harness's own CLI, for a harness with no
per-chat transport (Hermes): awui prints it, and `--apply` runs it, and neither edits the file. Running
a chat through awui is enough, the user configures nothing, their own MCP servers still load
beside awui's, and nothing awui passes may tell the CLI to ignore them (`--strict-mcp-config`
belongs to the usage probe, which wants no servers at all, never to a chat's child).

The HTTP endpoint and the bridge also offer the orchestration skills (`council`, `advisor`,
`handoff`) as `prompts/list`/`prompts/get`, from `GET /api/orchestration/prompts`; the `-e`
extension has no prompt API, so Pi and omp get the same words as the files under `skills/`.
Whether a client shows MCP prompts as commands is unverified except for Claude Code.

Both MCP paths serve `tools/list` with `inputSchema`; the catalogue's own field is `parameters`,
which the `-e` extension reads. That mapping is not cosmetic: Claude Code 2.1.322 and Codex
0.167.0 validate the result against the protocol and drop a tool that lacks `inputSchema`, so it
happens at the boundary in `orchestration/mcp.ts` and in `extensions/orchestrate-mcp.mjs`.

Codex 0.174 deprecates `[features].multi_agent`, which still controls its V1
subagent fallback. awui shows the deprecation once in a chat and reports the
deprecated key in `awui doctor` when Codex exposes it in an active config layer.
Remove the key to use Codex defaults, or replace it with
`[features].multi_agent_v2 = true` to explicitly enable the V2 runtime. awui's
delegation tools use the per-chat MCP server independently of Codex subagents.

## 3. Capabilities: declare only what works

Each flag hides or shows something; declaring one the agent cannot honour
leaves a button that fails. Gate any server route on the flag too.

| Flag | What it turns on | Read in |
|---|---|---|
| `supportsSteer` | Sending while a run is going (steer) | `Composer.tsx`, `chat.ts` |
| `supportsFollowUp` | Queueing a message for after the run | `Composer.tsx`, `App.tsx`, `chat.ts` |
| `supportsQueueEdit` | Editing or removing a queued message | `Composer.tsx`, `chat.ts` |
| `supportsModelSelection` | The model pill and picker | `ComposerControls.tsx`, `App.tsx`, `chat.ts` |
| `supportsThinkingLevel` | The thinking/effort pill | `ComposerControls.tsx`, `App.tsx`, `chat.ts` |
| `supportsThinkingDefault` (optional) | Clearing the effort override: a real Default stop whose selection returns to the model's own default; an empty choice is accepted only here | `ComposerControls.tsx`, `Chat.setConfig`, `patchConfigSchema` |
| `supportsAgentSelection` (optional) | The primary-agent pill (`ChatConfig.agent` / `.agents`) | `ComposerControls.tsx`, `App.tsx`, `chat.ts` |
| `supportsPermissionMode` | The permission pill, switchable mid-run | `ComposerControls.tsx`, `App.tsx`, `chat.ts` |
| `supportsCompact` | Compact, and the full-context chip | `Composer.tsx`, `App.tsx`, `chat.ts` |
| `supportsRename` | Renaming the chat | `App.tsx`, `chat.ts`, `app.ts` |
| `supportsFork` | Fork from a finished turn | `App.tsx`, `app.ts` |
| `supportsBranches` (optional) | The session file keeps the paths an edit or retry left behind: `GET /api/chats/:id/branches` lists them (`listBranches`), `POST /api/chats/:id/branch` continues one in a new session (`forkBranch`); awui-tui's *Branches…* sheet (Pi, omp; `session-branches.ts`) | `app.ts`, `crates/awui-tui` |
| `supportsHandoff` | Being the target of a cross-harness handoff | `App.tsx`, `ComposerControls.tsx`, `app.ts` |
| `supportsRewind` | Edit/Retry a past prompt in place | `App.tsx`, `SidePane.tsx`, `chat.ts` |
| `supportsResumeCommand` | Copy resume command | `Sidebar.tsx`, `App.tsx`, `app.ts`, `resume-command.ts`, `HandoverDialog.tsx`, `handover.ts` |
| `supportsHtmlRender` | awui's render tool is wired into the child | `chats/manager.ts` |
| `supportsExtensions`, `supportsInteractiveRequests` | Declared for honesty; no client reads them today | — |
| `supportsProjectFolders` | The project folder flow (start-screen pick, folder chip, project chip, grouped sidebar). False: runs on home, flat dated history | `App.tsx`, `StartScreen.tsx`, `Sidebar.tsx`, `SidePane.tsx`, `start-screen.ts` |
| `webOnly` | The harness's chats only make sense on the web UI; awui-tui and Tern omit it from their harness lists | `vendor/tern/src/atui/state.ts` |

## The context ring: the harness's own figure, or nothing

`LiveChat.getContextUsage()` feeds the composer's context ring. Answer it from
something the harness itself reports, and answer `null` while it cannot say: the
ring hides rather than showing a number awui worked out. The panel's *breakdown*
(system prompt, tools, messages) is the one estimate, and it is labelled as one;
the used/window total never is. A resumed chat seeds the figure from the
harness's own file where the live report comes only with the next turn.

| Harness | Where used and window come from | Unknown while |
|---|---|---|
| Pi | `get_session_stats`' `contextUsage` (`tokens`, `contextWindow`, `percent`) | no model is selected, or right after a compaction — Pi answers null tokens until a response measures the new context |
| omp | `get_state`' `contextUsage` | the state carries no window |
| Hermes | the usage gauge (`context_used`, `context_max`, `context_percent`) on `session.usage`, `session.info`, and the turn's `message.complete` | the gateway names no gauge at all |
| Claude Code | `get_context_usage` (detail `summary`): `totalTokens` over `maxTokens`, with its own categories | a CLI too old to register the control request |
| Codex | `thread/tokenUsage/updated`: `last.totalTokens` over `modelContextWindow`, which the app-server replays on `thread/resume` | no turn has reported token usage yet |
| Grok Build | ACP `usage_update`'s `used`/`size`; without one, the last turn's prompt size over the model's `totalContextTokens` | the handshake names no window for the model |
| DeepSeek Harness | `usage_update` while the chat runs, else the session log's last usage over its `contextWindow` | neither the stream nor the log carries it |
| OpenCode | the last finished step's tokens over the model's context window | no step has finished, or the catalog has no window |
| awui (read-only Pi) | Pi's, through the same adapter | as Pi |

**The figure follows the run and the model.** The chat asks again at most every
three seconds while a run works, once more when it settles, and right after a
model switch. Three things make that true for a harness:

- `getContextUsage(quick)`: `quick` is a question asked mid-run. Answer the total
  and leave out the parts when they cost a read of the whole session.
- The window belongs to the model in force, not to the last turn. When a harness
  states its window only with a turn's answer, keep the tokens and take the
  window from the catalogue as the model changes (`ContextReading` in
  `context-reading.ts`, `context_reading.rs` in Rust). A model whose window the
  catalogue does not name answers `null` until its first turn.
- `context_changed`: emit it when a newer figure arrives on its own.

A figure read mid-run, or a new window over the same tokens, is marked `interim`:
it moves the ring and adds no point to the per-turn line.

Two figures arrive *after* the event that settles a run — Hermes's turn usage
rides `message.complete`, which the gateway sends before its `session.info` — so
an adapter remembers the gauge from any payload that names it rather than
reading one event kind. The clients only pick a colour from the percentage: 75 %
turns the ring amber and 90 % red (`src/web/context-tone.ts`, with the native client and
Tern meters ramping in their own ramps). Colours are the theme's tokens, never
values in the component.

## 4. Every file a new harness touches

From the commits that added OpenCode (`9708e6a`) and Grok (`7bd583b`).
Required:

| File | Change |
|---|---|
| `src/server/harness/<id>.ts` | The adapter. Wire and SDK types never leave it (AGENTS rule 3). |
| `src/server/harness/<id>-transcript.ts` | When the agent's history lives in its own files (Grok, DSH): the pure reader, fold, and usage parser, tested without a process. |
| `src/server/harness/registry.ts` | One line in `factories`: `<id>: (config) => new XAdapter({ home: config.home, ...config.launch.<id> })`. |
| `src/server/config.ts` | Add `<id>` to the default `harnesses` list (and the doc comment above it). |
| `src/server/user-config.ts` | `harnesses.<id>` in the schema (`launchSchema` if it takes `command` and `args`), and `<ID>_BIN` in `BIN_ENV`. |
| `tests/fixtures/fake-<id>.mjs` | A scripted stand-in speaking the recorded wire (section 5). |
| `tests/unit/<id>-adapter.test.ts` | The adapter against the fake. |
| `tests/unit/config-events.test.ts` | The default harness list. |
| `tests/smoke/real-harness.test.ts` | One row in `harnesses`, a `SMOKE_<ID>_MODEL` if its model names differ, and its live-children counter. |
| `config.example.yml` | The `<ID>_BIN` line and an example under `harnesses:`. |
| `README.md`, `docs/architecture.md`, `docs/configuration.md`, `docs/testing.md` | The harness list in the pitch; a `## <Name>` section (how it is driven, sessions, runs, decisions, config) in architecture; its launch settings and config dir row in configuration; its tests in testing. |
| `AGENTS.md` | The adapter list in the code map and the fixture list in Testing. |

As needed, when the agent's tools or results look different from the others:

| File | When |
|---|---|
| `harness/agent-events.ts` | `toolCategory()` misfiles its tool names; `PATH_KEYS` misses its path argument (Grok's `target_file`). |
| `harness/tool-diff.ts` | Its edit results carry a diff in a new shape. |
| `harness/subagents.ts` | It delegates to subagents. |
| `harness/plans.ts` | It hands plans over for review. |
| `herdr.ts` | herdr reports its panes' sessions in a shape `paneSessionId` does not know (the pane's `agent` must be awui's harness id). |
| `vendor/tern/src/atui/neat.ts`, `crates/awui-tui/src/icons.rs` | The client's one-character mark and spinner frames; without them it gets its initial and the default spinner. |
| `src/web/components/HarnessMark.tsx`, `src/web/public/harness-marks/<id>.png` | Its recognizable mark in the web's harness selectors (monochrome, themed by accent, not its running/status dot). Unknown ids get the neutral ACP glyph; custom `harnesses.acp` entries can upload one locally instead. |
| `src/server/harness-marks.ts` | Only for custom ACP icons (no brand SVG served as active content): a validated, stored 64 × 64 bounded PNG, served authenticated from the app's state-folder store. |

## 5. Tests

- **The fake CLI is the main tool.** Model it on `fake-grok.mjs`: a header
  comment listing the prompt words that pick a scenario (`tool`, `ask`, `diff`,
  `think`, `slow`, `fail`), `--version` answered like the real CLI, every
  prompt, answer, and cancel recorded in `$FAKE_<ID>_STATE` so a test can see
  what went out, and session files written in the agent's own layout under a
  temp home. **Record frames from the real CLI rather than inventing them**, and
  name the version they came from.
- **Be as strict as the real thing.** If the agent refuses unknown fields, the
  fake must too (`fake-hermes.mjs` refuses unknown `session.resume` keys, as
  0.22.2 does); a lenient fake passes the very bug users hit.
- **The adapter test** opens chats through the adapter, drives them with
  `Chat`, and checks in `afterEach` that the adapter's live-children counter is
  back to zero. Cover: new chat, streaming, a tool with a diff, an approval
  round trip, stop, model and level changes, listing, and resume — including
  that `live.nativeId` is the resumed id.
- `npm run typecheck && npm test` must pass; run the smoke test against the real
  CLI (`SMOKE=1`, with a model only when you mean to spend tokens).

## 6. Check it on the real server

Unit tests prove the adapter against the fake; this proves it against the
agent on this machine:

1. Build the binary inside `devenv shell` (`npm run build:binary`). The user's
   `awui.service` runs it: check for live chats and ask before restarting it
   (AGENTS.md, Environment).
2. `curl -s http://127.0.0.1:4783/api/bootstrap` lists the harness as
   `available`, with no warnings.
3. Open a scratch project (`POST /api/workspaces/open {"path": …}`), start a
   chat (`POST /api/chats {"harnessId","workspaceId"}`), and resume a real
   session **twice** (`POST /api/chats/resume {"harnessId","workspaceId","sessionId":"<id>:<native>"}`):
   both calls must return the same `chatId` with a `sessionId`, and only one
   child process may run.
4. Dispose every chat you made (`POST /api/chats/<id>/dispose`) and check that
   no child of the server is left.

## Pitfalls already paid for

- **A background command has two halves.** The call that starts it returns at
  once, and the end arrives later as text written for the agent, often as a
  "user" message, sometimes in a turn the harness starts by itself. Read both:
  the start as a job (`jobsFromCall` in `harness/jobs.ts`, or the call's own
  `facts.jobs`), the end through `endedJob` with `jobEndEvents` (live) and
  `jobEndMessage` or `applyJobEnd` (history), so no client ever sees the raw
  text. A turn the harness starts itself is announced with `busy`, before the
  notice. Prove it with the scripted CLI's `background` prompt and
  `expectEndedJob` (`tests/helpers/background-job.ts`; Rust's twin is in
  `awui-harness`'s `testing.rs`).

- **An adapter may run as an instance.** config.yml's `harnesses.instances`
  builds a second copy of a built-in (pi, omp, claude, codex, grok, dsh) with
  the instance's launch, then sets its `id`, `displayName` and `baseId` on the
  built adapter (`asInstance` in `registry.ts`). So never read `this.id` or
  `this.displayName` in a constructor, never hard-code the id in a session or
  status, and read the harness's folder from the launch's environment
  (`options.env`), not `process.env`, or the copy shares the original's sessions.
  A new built-in that keeps its sessions in one folder a variable moves joins
  `INSTANCE_FOLDER_VARS` in `protocol.ts`.

- **Version skew.** Users run the stable release, which can trail the main
  branch by weeks. Send only fields the installed version declares, and test
  against the version users have. (Hermes: `display_projection` on resume.)
- **The stored id must be known at once.** `ChatManager` keys the single-writer
  rule on `LiveChat.nativeId`. If it is null after a resume, a second resume
  starts a second child on the same session. When the agent's reply does not
  name the session, take the id you resumed. (Hermes 0.22.2 names it only as
  `resumed`.)
- **Find the real executable.** Installers write wrapper scripts of every
  shape; prefer a launcher's own "print your command" flag over parsing it, and
  never fall back silently to a system interpreter. (Hermes: the installer's
  if (!ctx.envSet.has("ALLOWED_TAILSCALE_USERS") && !sameList(v.allowedTailscaleUsers.map((u) => u.toLowerCase()), r.allowedTailscaleUsers)) {
    out.push("allowedTailscaleUsers");
  }
  // ACP agents are built into the registry at startup, so a changed list takes effect with the next server.
  if (JSON.stringify(acpAgents(c, ctx.home)) !== r.acpAgents) out.push("acpAgents");
- **Settled means settled.** A message end is not the end of a run; tool calls
  and follow-ups can still come. Emit `settled` only on the agent's own signal.
- **Never mint a server-owned request id.** Two prefixes belong to awui, not the
  harness: `dc-` is a `request_decision` card the orchestrator answers through its
  own gate, and `mem-` is a bot's Remember-this card (`mem-<id>-edit` is its
  edited-row input). `Chat.answer` hands either to that gate and never to
  `LiveChat.answer`, so a harness question whose id happened to start with one of
  them could not be answered at all: the person's answer would be refused with
  "already answered or cancelled". Use any other shape for the harness's own ids.
- **A mid-turn steer is a user row at once, not a list entry.** Hermes splices the text
  into the running turn's next tool result. It never echoes the row and it has no
  event for the tool boundary, so the adapter emits `user_message` as soon as
  `session.steer` answers `queued`: `chat.ts` marks it an interjection of the run
  (Hermes Desktop shows the same note). A "waiting" list instead could only be
  cleared when the turn ended, so it kept claiming the message waited after the
  model had read it. The Steering list stays empty, and `supportsQueueEdit` stays
  false (Hermes holds the text itself and takes nothing back).
  A follow-up is listed in `queue.followUp`, and its user row is emitted when its own
  turn starts (`message.start`), because that row opens that turn and not the one
  running. A refused or failed steer (a stale `execution_generation`, nothing running
  to take it) becomes a `notice` plus that same follow-up: never a silent demotion to
  the next prompt. Pi and omp do this from their harness's own `queue_update` frames.
- **Keep the child's environment its own.** Strip variables that belong to a
  different harness (omp and `PI_*`), set the ones that keep it quiet
  (`GROK_DISABLE_AUTOUPDATER=1`), and never pass flags that loosen its
  permissions.
- **Never edit the agent's session files.** Forks and handoffs may add a
  brand-new session file in the harness's own store (Pi, omp, and Claude Code
  do); every existing session file is read-only, and a running harness's own
  process stays the only writer of its session.
- **A Hermes handoff is a seeded create, not a turn.** `session.create` takes `messages` (rows of `role` user, assistant or system with non-empty string `content`, or its `text` alias) and persists them with the new session before any prompt, so a handoff never runs a past turn. A seed row holds text only: tool records become `toolRecordText` in assistant rows (and read back as tool cards from the marker), thinking as its own paragraph, and pictures as text placeholders. The stdio `tui_gateway.entry` contract declares `messages`; a canonical gateway whose `runtime.describe` create fields omit it (Hermes 1.1.0 on this machine) refuses the field as unknown, so check the installed owner before relying on the canonical path.
- **An ACP app may replay nothing.** DSH's ACP surface deliberately sends no
  history on resume, so `history()`, the sidebar, and usage must come from the
  app's own store — DSH writes one zstd frame per append inside a single
  `session.v4.jsonl.zstd`, which Node's one-shot decompressor stops reading at
  the first frame. `dsh-transcript.ts` scans frame headers and decodes each
  frame itself. Test the reader against real files, including a torn last
  append.
- **An ACP app may stream only committed messages.** DSH's bridge sends each
  model step whole. Its loop publishes deltas in-process, so awui's Cordis
  plugin (`extensions/acp-flow.mjs`) wraps the stock bridge through its
  `config.stream` transport and adds them as an extension notification, loaded
  per child with a `--patch` overlay rather than installed. The committed
  chunks that follow repeat the text: hold them and compare, never append
  them. A plugin that fails to load leaves no ACP server at all, so watch the
  boot's stderr and fall back to the stock bridge.
- **An optional transport is a setup step, not an install.** DSH's `acp` bundle
  is not in every installation (the Nix package ships only the web and
  headless bundles). Discovery must name the pinned install command and report
  the harness unavailable, never start a chat that cannot answer; the profile
  itself is DSH's own store and lives under `~/.dsh`.
- **Resume needs the session's providers.** DSH refuses a session whose
  recorded model route has no registered adapter. A profile that mounts fewer
  providers than the one that wrote the session can list it but not resume it;
  say so in the setup docs rather than rewriting the session.
