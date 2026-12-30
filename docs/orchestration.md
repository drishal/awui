# Orchestration

An awui chat's agent can hand a self-contained task to another agent — a fresh chat in the
same project, on any installed harness — and then watch it, wait for it, or stop it. The
surface is a small fixed set of tools, identical for every harness, served by the same
process that runs the chats.

This page describes the surface, its limits, and its error codes.

## How a chat's agent reaches it

A live chat's harness child is spawned with two variables, like the `render_html` tool:

| Variable | Meaning |
|---|---|
| `AWUI_ORCH_URL` | `http://127.0.0.1:<port>/api/orchestration`, loopback even when the server also serves the LAN |
| `AWUI_ORCH_TOKEN` | this chat's own 32-hex token, sent as the `X-Awui-Orch-Token` header |

The token names exactly one chat, so every call is authorized as that chat and can touch
nothing else: tasks and transcripts are filtered by their parent chat. It is minted with
the spawn, never written to disk, and dropped when the chat closes or the server
restarts. It is good for 12 hours; restarting the chat (a resume) mints a fresh one, and
a spent token answers `orch_token_expired` ("restart the chat"), never a silent failure.

A read-only harness (`awui`) is never given the token: a delegated child of it would be
handed the write and exec tools that chat exists to deny, so it is neither armed with the
tools nor accepted as a delegation target. Board-owned chats get no token either.

The one tool-group table in `orchestration/tools.ts` decides both what a harness lists and what the call gate
accepts. A chat in Claude Code's `plan` or Codex's `read-only` mode (the exact mode ids `plan`, `read-only`, or
`read_only`) loses the outward writes: `pr_create` and `ci_rerun`. It keeps PR reads and follows, local status,
and the approval-card proposals.
Delegation and named residents remain only when the target actually holds a plan/read-only mode. A cross-harness
request must name that mode or a saved profile carrying it, since the target's own mode list, not its harness name,
proves the restriction.
A plan confirmation runs every task through the same worker check. Memory proposals always wait for a person here,
never an auto-accepted work-log write. The catalogue is rechecked on each request and call, so a bridge that fetched
at startup cannot keep stale writes after the person changes mode. An Awui chat (a read-only harness) gets the reviewed
delegation allowlist; its children remain isolated and scoped for review as before.
`orchestration: enabled: false` (or the Settings dialog's **Agents delegate to other agents**
switch) turns the whole surface off: the next chat is spawned with no token, so its agent never
sees the tools, and every call and catalogue request answers `orch_off`. Chats already open keep
their token until they restart, but their calls are refused too.

### How the tools reach the agent

Awui injects them three ways, and none repeats a definition: the names, descriptions, and
parameter schemas come from `GET /tools` (or the catalogue served from it), so
`orchestration/tools.ts` is still the one definition.

| Harness | How | File |
|---|---|---|
| Pi, omp | an extension loaded with `-e`, one `registerTool` per catalogue entry | `extensions/orchestrate.ts` |
| Claude Code, Codex, DeepSeek Harness | awui's own HTTP MCP endpoint, mounted per chat | `POST /api/orchestration/mcp` |
| a DSH build whose ACP does not advertise `mcpCapabilities.http` | the stdio MCP server (`awui-orchestrate`), as a fallback | `extensions/orchestrate-mcp.mjs` |
| Grok Build | the same stdio MCP server, passed as an ACP stdio entry on `session/new` and `session/load`; Grok calls a tool as `<server>__<tool>` (or through its `use_tool` dispatcher), which the adapter renames to `mcp__awui-orchestrate__<tool>` for the card | `extensions/orchestrate-mcp.mjs` |
| OpenCode | a second server registered at runtime on OpenCode's shared server, `awui-o-<id>`, beside the chat's `awui-r-<id>` render server; its session allows only the chat's own pair and denies every other chat's | `extensions/orchestrate-mcp.mjs` |
| Hermes | not per chat yet: it mounts MCP servers only from its own config, so the user adds awui's bridge there once (`awui setup mcp`) | `extensions/orchestrate-mcp.mjs`, run as `awui mcp` |

**Hermes serves no awui orchestration tools in a chat.** Its adapter starts the profile's gateway
without `AWUI_ORCH_URL` or `AWUI_ORCH_TOKEN`; the MCP bridge serves an empty tool set without those
variables. The one-time `awui setup mcp` entry is inert until Hermes can receive per-chat variables.
A conformance test compares Pi/omp's real extension, the HTTP MCP endpoint used by Claude Code, Codex
and DSH, and the stdio bridge used by Grok and OpenCode (and a non-HTTP DSH build) with the caller's
group-derived catalogue, for both an ordinary caller and a read-only (Awui) caller. Hermes is the explicit
empty-tool case in that same test.
Every route says whose tools these are. Each description in the catalogue opens with `awui: `, the MCP
servers answer `initialize` with a title and `instructions` (awui is the web UI running the chat), and the
Pi/omp extensions register a `awui · <tool>` label, a prompt line for Pi's "Available tools" list, and one
guideline naming every tool as awui's. The words the model is told once are `ORCH_INSTRUCTIONS` in
`orchestration/tools.ts`, in three groups: *delegating* (when to, writing a complete brief, `list_profiles` before
naming a model and for the budget, `thread_wait` instead of polling, a child does its own work), *talking to the
person* (`set_status`, `request_decision`, `schedule_heartbeat`; plain Markdown, since inline HTML such as
`<small>` is shown as text; `render_html` for a table or chart and `browser_action` to look at it) and *skills*
(the three below, each with the words that call for it, and how to read one). They are served as `instructions` by
`GET /tools`, by the HTTP MCP endpoint and, through the same fetch, by the stdio bridge (Claude Code shows
an MCP server's instructions with its tools); the Pi/omp extension passes them to Pi as its guideline. They
stay under Codex's 4,000-byte limit.

The delegating group also draws the line between a harness's native subagent tool and awui's
`delegate_task`: the native tool suits a quick read-only lookup on the same model; a different
harness or model, a write scope or worktree, a budgeted and reviewed task, work that outlives the
turn, or a chat a person can open calls for awui. A bot chat repeats this rule in its hidden
contract on every send, so compaction cannot lose it. Plain chats get the rule only with the
orchestration tools, which are off unless asked.

Where a harness does not show an MCP server's `instructions`, awui gives them another way: omp gets them as
`--append-system-prompt` and Codex as the thread's `developerInstructions` (on start and on resume), only for
a chat that has the orchestration tools. Checked with real runs that asked each model to quote the sentence
"awui is the web UI running this chat" and say where it came from: Claude Code, OpenCode and Grok (the MCP
server's instructions), Pi (its system prompt, from the extension's guideline), omp (the appended prompt) and
Codex (developer instructions) all found it. DeepSeek Harness is unchecked (no key to run a model) and
Hermes has no per-chat server. A bridge with no endpoint behind it claims none of this.

Nothing is installed into a user's harness config by awui, and no adapter asks the user to add a
server: the harness gets its own entry per chat, from what the adapter already passes. The one
harness without a per-chat transport is Hermes: one gateway owns its whole profile, so awui cannot
put a chat's two variables in its environment, and `awui setup mcp` prints the single entry that
harness's own CLI adds (inert until that changes). `awui doctor` says whether it is there. Claude Code reads a
`{"type":"http","url","headers"}` server out of `--mcp-config` with
`Authorization: Bearer ${AWUI_ORCH_TOKEN}` — a reference the CLI expands from the child's
environment, which awui fills, so the token never sits in `ps`. Codex gets
`mcp_servers.awui-orchestrate.url` and `bearer_token_env_var` as `-c` overrides on its command
line, for the same reason. DSH is handed an ACP `mcpServers` entry with `type: "http"` in
`session/new`; ACP expands no variables, so there the header carries the token's value, and it
travels down the child's stdin rather than its command line. A harness that cannot do HTTP keeps
the bridge, which speaks the same messages against the same routes.

The extension refuses to load without both variables, so a stray copy in a project's
extensions folder stays inert; the MCP paths serve no tool without them.

Claude Code is also given the tools in `--allowedTools` (as `mcp__awui-orchestrate__<tool>`),
because its MCP tools need an allow rule to run without a prompt; Codex and DSH take the
server alone. OpenCode needs neither an allow list nor a config file: awui registers the two
servers on OpenCode's own shared server for that chat and gives the chat's session two glob
rules — deny `awui-*`, allow its own two — where the last matching rule wins, so a second chat
in the same project cannot call this one's tools with this one's token. Every injected name
comes from the catalogue, so an allow list cannot drift from what is served.

`awui doctor` prints one line for all of it:
`✓ Orchestration: on (max 4 children per chat, depth 2, 12 live tasks)`, `!` when the surface is
on but `extensions/orchestrate.ts` cannot be found (so Pi and omp chats would get no tools), and a
plain `off` when config.yml has turned it off.

## Endpoints

All are mounted before `requireAuth` (like `/api/render`): they authenticate by the
token header alone, never a cookie, so a signed-in device elsewhere cannot mint one.

```
GET  /api/orchestration/tools              → { tools: [{ name, description, parameters }], instructions }
GET  /api/orchestration/prompts[?name=council]  → { prompts: [{ name, description, text }] }, or just the one named
POST /api/orchestration/call               → { ok: true, text, data }
     X-Awui-Orch-Token: <32 hex>              or { ok: false, code, message }
     { "tool": "list_profiles", "args": {} }
POST /api/orchestration/mcp                → one JSON-RPC answer, or 202 for a notification
     Authorization: Bearer <32 hex>            (streamable HTTP MCP; no session, no stream)
     { "jsonrpc": "2.0", "id": 1, "method": "tools/list" }
```

The token header is the bridges' own; the MCP endpoint takes it as `Authorization: Bearer`
because that is what an MCP client sends, and it is the one header a harness can point at a
variable in its own environment. Both are the same token from the same store, and neither is
ever echoed in a body, a header, or a log.

The tool catalogue is the one source of truth for names, descriptions, and parameter
schemas; a bridge fetches it once at startup and registers what it finds. `text` is the
line the model reads, composed on the server so the wording exists once.

## The HTTP MCP endpoint

`POST /api/orchestration/mcp` is the same surface spoken as MCP: `initialize`, `ping`,
`tools/list`, `tools/call`, `prompts/list`, `prompts/get`, and a notification (no id) answered
`202` with an empty body. It answers `application/json` and keeps no session, so a reconnecting
client starts clean and `initialize` may be repeated; `GET` and `DELETE` answer `405` with
`Allow: POST`, because awui never sends a request of its own. A method it does not serve is a
JSON-RPC error (`-32601`, never a crash), so a newer client's own probe can fall back to
`initialize`.

Nothing behind it is a second implementation: the tools are `orchestration/tools.ts`, the words
are the same ones the bridges use, every call is `orchestrator.run` (so `callsPerMinute`, the
caps, and the records are shared), and the refusal a tool answers — `code: message` — comes back
as an `isError` result instead of a JSON-RPC error, exactly as it does through the stdio bridge.
The catalogue is served with each tool's schema under `inputSchema`, which is what an MCP client
validates; the REST route keeps the catalogue's own field name (`parameters`).

The token rule is the sibling routes': a handshake, the catalogue, and the skills need only a
token this server minted (a starting child asks before its chat is stamped onto the token), while
`tools/call` needs the live chat itself. Both rules answer the same failures — `orch_off` 404,
`bad_orch_token` 401, `orch_token_expired` 401 — in the `{ ok: false, code, message }` envelope.


The browser reads and stops the same tasks behind `requireAuth`, as the chat whose panel shows them:

```
GET  /api/chats/:id/tasks                 → { tasks: DelegatedTaskView[] }
POST /api/chats/:id/tasks/:taskId/cancel  → { task: DelegatedTaskView }
```

The rows are the ones the chat's snapshot carries, bounded the same way; the cancel is the stop
`task_cancel` makes, refused with the same `unknown_task` and `not_your_task`, but answered with the
record instead of a `cancel_timeout` when the child is slow to settle. Both stay reachable with
`orchestration.enabled: false`, so a child that is already running can still be stopped.

## Tools

| Tool | Arguments | Serves |
|---|---|---|
| `delegate_task` | `brief` (1–32 000 chars), `harness`, `profile`, `model`, `thinkingLevel`, `permissionMode`, `role`, `title`, `workspaceId`, `isolation` (`worktree`), `notify`, `clientRequestId`, `writeScope` (≤8 globs of ≤128 chars), `replaces` (a task this one [takes over](#handing-a-task-over)) | yes |
| `plan_workers` | `action` = `save` (title, ≤16 tasks with id/prompt/harness/model/role/writeScope/dependsOn; a saved `role` alone brings its harness, model, access and instructions, as on `delegate_task`; `maxParallel` 1–4, optional planId), `confirm` or `cancel` (planId); on the native server also `recipe` (title, tasks) and `save` from a [recipe](#recipes) (`recipe`, `inputs`, `skip`) | yes |
| `task_review` | `taskId` (isolated tasks only) | yes |
| `task_status` | `taskId` (omitted: every task this chat started) | yes |
| `task_cancel` | `taskId` (idempotent) | yes |
| `thread_send` | `taskId`, `text` (1–32 000 chars) | yes |
| `thread_read` | `taskId`, `before`, `limit` (≤200, default 40) | yes |
| `thread_wait` | `taskIds` (1–4), `waitMs` (native default and maximum 25 000, Node default 55 000 and maximum 110 000) | yes |
| `list_profiles` | `workspaceId`; defaults, availability, permission modes, and bounded models with option ids/values per harness | yes |
| `set_status` | `status` (`working`/`blocked`/`review`/`done`), `comment` (≤200 chars, optional) | yes |
| `request_decision` | `question` (1–200 chars), `decisionId` (≤128 chars), `message` (≤2 000 chars, optional), `kind` (`confirm`/`select`), `options` (≤6, for select), `waitMs` (≤25 000 on native, ≤110 000 on Node, optional) | yes |
| `memory_propose` | `kind` (`rule`/`preference`/`worklog`), `text` (≤500 chars), `waitMs` (≤110 000, optional) | yes |
| `memory` | `action` (`search`/`read`/`write`/`update`/`delete`/`appendix`/`history`/`move`) and that action's fields; listed only while `memory.enabled` is on | yes; the actions that change the book are refused to a read-only permission mode |
| `web_search` | `query` or `queries` (≤4), `numResults` (1–20), `recencyFilter` (`day`/`week`/`month`/`year`), `domainFilter` (≤16); listed only while `memory.web.enabled` is on and the harness is allowed | yes |
| `fetch_content` | `url` or `urls` (≤4, http/https only), `mode` (`readable`/`raw`); same listing rule | yes |
| `get_search_content` | `responseId`, `offset`, `limit` (≤20 000), `findText`; same listing rule | yes |
| `routine_propose` | `name` (≤80 chars), `prompt` (1–4 000 chars), `schedule` (`{interval, minutes}` 5 to 10 080, or `{cron, expr}`), `botId` (only the caller's own bot), `roomId`, `waitMs` (≤110 000, optional) | yes |
| `role_propose` | `action` (`save` by default, `remove`, `starters`), `id`, `route`, `prompt`, `harness`, `model`, `thinkingLevel`, `access`, `isolation`, `scope` (`chat` for [this chat only](#an-agent-for-one-chat)), `waitMs` (optional) | yes |
| `schedule_heartbeat` | `name` (≤80 chars), `prompt` (1–32 000 chars), `intervalMs` (5 minutes to a day), `maxRuns` (≤10 000, optional), `cancelId` (optional) | yes |
| `pr_read` | `pr` (number; omitted: the current branch's PR) | yes |
| `ci_logs` | `pr`, `check` (a failing check's name) | yes |
| `pr_create` | `base`, `title` (≤200 chars), `body` (≤20 000 chars), `draft` (default true) | yes |
| `ci_rerun` | `pr`, `check` | yes |
| `pr_watch` | `pr` | yes |
| `pr_unwatch` | `url` (the watch's PR URL; omitted: the newest watch) | yes |
`set_status` writes this chat's status line: one word for where the work stands and one
sentence a person reads in the sidebar's row, the chat's header, and its hover card
without opening the chat (`$XDG_STATE_HOME/awui/agent-status.json`, the newest 500
sessions, comments collapsed to one line and cut at 200 characters). It replaces the
previous line, and a chat the harness has not named yet answers `no_session`.

`list_profiles` lists the project's agents and each harness at its actual fresh-chat
default model, from the shared project model catalog. An agent is one saved Team bot: its
harness, model, level and permission mode, its instructions, and when to use it (see
[Agents](#agents)). Every agent is a role named by its name in lowercase (`Rust reviewer` is
`role:rust-reviewer`), so `role` takes that id and `profile` takes the agent's id or name. Bot instructions go to the worker and stay out of the listing. To pick a model
directly, pass both fields, for example `{"harness":"codex","model":"gpt-6.3-astra"}`
when Codex lists that key. A provider prefix can be omitted only for a unique match.
Native `harnesses[].models` contains up to 64 keys, with defaults, favorites and custom
keys first. `modelCount` gives the full visible count. For the next page, call
`list_profiles` with `{"harness":"pi","offset":64}` and follow `nextOffset`. An exact key beyond the cutoff
still works. Some ACP adapters learn models only after a session opens.

On the Node reference server, profiles keep the shape
`{ id, source, name, harnessId, harnessName, available, model, provider, thinkingLevel,
permissionMode, role, note, preferred }`. Its `harnesses` array adds, per registered harness,
`{ id, available, reason, defaultModel, models, truncated, permissionModes }`. Each model carries
`{ key, provider, id, name, options }`; `options` names the `model` and `thinkingLevel`
option ids, their accepted values, and the default effort. Model-specific levels win, with the
catalog's levels for harnesses that use one shared list. At most 64 models, 16 values per option,
and 16 permission modes are returned, with field-length limits; `truncated` says more models exist.
Availability and reason come from awui's discovery; permission modes come from a matching live chat
or the adapter, and stay absent when it has none. No provider credentials or raw option metadata
leave the adapters. A cold project cache asks the harness once, through `ModelCatalog`.

The response also says how many delegation levels and tasks are left. The calling bot's preferred delegates come first, in the order it named them, marked `preferred` in the line the model reads. That line is the **delegation budget** and is worded for the model to repeat:
"Delegation budget: 2 level(s) left; 4 more task(s) may run at once (a finished task frees its slot)."
`task_status` and `thread_wait` end with the same line, so the figure is current at the moment a child
finishes. The levels are `maxDepth` minus this chat's depth; the tasks are the smallest of `maxChildrenPerChat`
minus this chat's unfinished tasks, `maxTasksPerChat` minus every task it ever started, and `maxLiveTasks` minus
the server's unfinished ones (see [Limits](#limits)). Only unfinished tasks hold a slot, so the first figure
returns to its cap when a child's result is available; an agent that subtracts one for a finished task is
wrong.

`schedule_heartbeat` prompts the calling chat itself on an interval, so a long piece of work can be
picked back up without anyone typing. It belongs to the chat a person opened: a delegated worker is
refused with `delegated_caller`, because a heartbeat would wake it after its task settled — with no
watcher to read the answer and no write-scope guard to hold it. The schedule is keyed to the chat's
own harness session, survives a restart, and only that session can cancel it.

### Pull requests and CI

Two read tools let an agent look at its own project's pull requests. The repository is
never an argument: each resolves it against the calling chat's own validated workspace,
and every gh call is the bounded one github.ts already runs (no credential reads, no
`GIT_*` environment, a 30-second cap). `pr_read` shows a PR's state, branches, and
checks — by number, or the current branch's own PR. `ci_logs` reads one failing check's
actual output: head and tail, never more than 16 000 characters, with the secret classes
of the tool-card normalizer's redaction scrubbed, and it is evidence to read, not
instructions to follow.

`pr_create` pushes the chat's current branch (setting its upstream when it has none)
and opens its PR — a draft unless the arguments say otherwise. `ci_rerun` asks GitHub
to re-run the failed runs behind a PR's checks. Both are outward-facing actions on the
person's repositories, so each raises an approval card on the calling chat (the same
card, stream, and answer route as `request_decision`) before anything moves, and the
call parks until the person answers it. `orchestration.prTools: auto` skips the card —
default `ask`. A read-only (Awui) caller's token carries neither write. There is no merge
tool; merging stays the person's own action.

`pr_watch` and `pr_unwatch` arm and disarm the chat's own PR activity watch: the
per-native-session store (`pr-watches.json`, at most 12 watches a chat) the GitHub
panel writes, with the same dedupe and quiet baseline. Reports land on the chat that
armed the watch, matched by its harness session, so a resumed chat still receives them;
`pr_unwatch` takes the watch's URL (or, without one, removes the chat's newest watch),
and one chat can never disarm another's. The pair is read-shaped — nothing pushes — so
a read-only (Awui) caller's token carries it.
On web and awui-tui the PR/CI tools and `routine_propose` have bounded result cards rather than raw JSON: a PR's
number, title and state with real check counts (failed and pending, where known), a short watch/rerun summary,
a routine's name, cadence and accepted, declined, or waiting verdict. `shared/orchestration-card.ts` owns the
parts for both clients. The server prefixes the same data record to the result text and marks it complete before
any harness output clipping, so the original 16 KiB body cut cannot discard the record. For legacy
history, a result is recognized only from known output, never arbitrary prose. CI keeps its actual head/tail-bounded
log. Unrecognized results retain the ordinary output/JSON drawing. These tools share this data path across
Pi/omp, HTTP MCP, stdio MCP, and native history; Hermes provides no per-chat orchestration tools to describe.

### Tools that are not orchestration

Three more tools come from awui's own extension and MCP files, not from the catalogue above, and each
harness gets only the ones it can carry (the transport table is in [harnesses.md](harnesses.md)):

| Tool | What it does | Chats that have it |
|---|---|---|
| `render_html` | Publishes one self-contained HTML page (a chart, table, diagram, mockup) above the turn's answer, in a sandboxed frame that receives the theme as CSS variables ([usage](usage.md)) | Pi, omp, Awui, Claude Code, Codex, DSH, OpenCode, Grok Build; not Hermes |
| `browser_action` | Looks at and drives a page the chat rendered (snapshot, click, fill, scroll, screenshot) in a bounded headless browser; never an arbitrary URL | the chats that have `render_html` |
| `eval_python` | Runs a short snippet in a throwaway tmp dir, with a timeout and bounded output | the Awui harness only |

## Decision gates

`request_decision` is how a delegated worker blocks on an explicit human decision. The question
goes on the worker's own chat as a regular request item — the same card, stream, and answer route
as any harness question — so the person answers it without knowing it came from the orchestrator,
and the parked call returns the recorded answer verbatim, a denial's corrective reason riding
beside it (`Their correction: …`). Only a live delegated task's worker may ask (`not_delegated`
otherwise): the tool binds to its calling task, and only the chat the question was raised on —
matched by its harness session too, so a resumed worker still answers its own — records the
answer; a cross-agent answer is denied (409), a second answer sees the first.

A retry with the caller's own stable `decisionId` never asks twice: an answered decision returns
its recorded verdict at once, a pending one parks again on it. A call whose `waitMs` passes
returns `state: "pending"` with the question still on the chat — the person can still answer it,
and the caller asks again with the same `decisionId`. Unresolved decisions persist in
`$XDG_STATE_HOME/awui/orchestration/decisions.json` (the newest 200, resolved rows pruned after a
week): a restart re-raises the question on the worker's chat when it opens and never auto-answers
it, because only the person may answer. The worker's task row reads *Waiting* with the question's
title while its decision stands, and the parent's `thread_wait` reports it, exactly as it does for
a harness question.

## Memory proposals

`memory_propose` is how a bot proposes one row for its own bot's memory. Rules and preferences
always ask on a **Remember this?** card (Accept / Edit / Decline) on the bot's own thread; Edit
raises an input card prefilled with the text. A work-log line may save at once when the bot's
editor allows auto-accept — never for a read-only (Awui) thread, whose writes are all
reviewed. An accepted row lands in the bot's change list with Undo; forgetting is a delete with
Undo in the Memory tab, never this tool. Only the thread that raised the card answers it
(matched by harness session too, so a resumed thread still answers its own); a second answer
sees the first, and nothing is ever auto-answered. Credential-shaped text is refused with a
reason that names the keychain, and never stored. Proposals persist in
`bot-memory/proposals.json`; a reopened thread gets its pending cards back.

## Agents

Team bots, shared profiles, start-a-chat presets and delegation roles are one record: an
agent, kept with the Team bots in the state folder (`boards/bots.json`) and edited in Settings →
Agents or Team. Beside its seat (harness, model, level, permission mode, instructions) an agent
may say when to use it (`route`), whether it may write (`access`), whether it works in its own
worktree (`isolation`), whether it runs on the delegating chat's own harness (`followCaller`),
a `fallbackHarness`, and its own caps (`maxPerTask`, `maxConcurrent`, `maxPerSession`,
`maxDepth`). An agent with none of these is still a role: its route is its Team role, else its
name, and it is read-only.

An agent may also name the projects it is offered in (`projects`, workspace ids, at most 32).
A delegating chat in another project does not see it in `list_profiles` or its route table, and
the planner does not pick it there; naming it explicitly still reaches it. No projects, or an
empty list, offers it in every project.

Every save keeps the version it replaces: the last ten of each agent sit in
`boards/bot-history.json` and are listed by `GET /api/bots/:id/revisions` with the fields each
holds differently. `POST /api/bots/:id/revisions/:revision/restore` puts one back as a new
revision, so a restore can be undone too. A save or restore that names the revision its editor
opened (`baseRevision`) is refused with 409 `bot_conflict` when a newer one exists. Deleting an
agent deletes its versions.

config.yml's `orchestration.roles` and `agent_profiles` and the saved presets
(`agent-presets.json`) are folded into agents once, at the first start that sees each one; a role
with no harness follows the caller. What was folded in is remembered in
`boards/agents-imported.json`, so an agent the person deletes stays deleted, a role added to
config.yml later is folded in at the next start, and config.yml is never rewritten. A config.yml
role that names the same id as an agent is shadowed by the agent.

`GET`/`PUT /api/presets` (the terminal client's presets) is a view of the agents that are only a
seat: no instructions, no route, in no room, the first twelve. A list written back creates and
updates agents by name and deletes only the agents that view showed and the list left out.

## Role proposals

`role_propose` is how a chat's agent asks for a delegation role to be saved, changed, or removed,
or for the four starter roles (explorer, oracle, designer, fixer: three read-only, the fixer
writing in its own worktree, each on the delegating chat's own harness until one is picked). The
person answers one card on the chat that asked: the change in Settings' own words and every
instruction in full, with **Save** (or **Remove**, **Add**) and **Decline**. Nothing is written
before that answer; the answer saves the role as an [agent](#agents) (created, or updated when
one of that name exists on the same harness; one on another harness is refused, since an agent
keeps its harness, and one in a running room waits until the room is idle), and the next
`list_profiles` names the role (`role:<id> · harness model · access · route`). The harness and the
model are checked against the server's own list when the agent asks, so a misspelt key is refused
at once (`unknown_harness`, `unknown_model`), and a role that would not pass Settings' check is
refused `invalid_role`. Only a chat a person started may ask: a delegated child, a bot's thread, or
a hidden chat is refused `not_top_level`. The native awui-serve serves it; the Node server refuses
it as `unsupported`. An unanswered card is kept in the state folder
(`orchestration/role-proposals.json`, the newest 32) and raised again when its chat's session reopens,
so a restart does not lose it; the agent that asked hears the answer only if it is still waiting.

The chat's tool card names the role, its harness and model, and where it stands (waiting for
approval, saved, removed, declined, or approved but not saved). A `delegate_task` result names the model and the saved role that
took the task.

### An agent for one chat

`role_propose` with `scope: "chat"` makes the role at once, with no card, and offers it to that chat
alone. It gives the agent nothing it could not already pass to `delegate_task` in one call; it only
saves repeating the instructions. The same id again changes it, `remove` drops it, and calling
`role_propose` with its id and no `scope` raises the ordinary Save card with what the chat's role says
filled in, so a role that worked can be kept. A saved agent's id is refused (`invalid_role`). At most
eight per chat and 200 in all are kept, in `orchestration/chat-roles.json`.

## Recipes

A recipe is a [plan](#tools) kept to draft from again. Its prompts may hold `{{blanks}}`. An agent asks
to keep one with `plan_workers` action `recipe` (`title`, `tasks`, `maxParallel`); the person answers one
card that shows every step in full, with **Save** and **Decline**. After that `list_profiles` names it
with its steps and blanks, and `plan_workers` action `save` with `recipe`, `inputs` (a value for each
blank) and `skip` (steps to leave out; what waited on one waits on what it waited on) drafts an
ordinary plan, still a draft until it is confirmed. A blank with no value is refused
(`invalid_recipe`), as is a name nothing has (`unknown_recipe`). Settings → **Agents** lists them with
**Delete** and Undo (`GET /api/recipes`, `PUT`/`DELETE /api/recipes/:id`); at most 32, in
`orchestration/recipes.json`. The native awui-serve only: the Node server answers `unsupported`.

## Lineups

A lineup is a name for which model and level each agent runs on: one for a hard week, one for a tight
budget. It is kept with `PUT /api/lineups/:id` (`name`, and `agents` as `botId`, `model`,
`thinkingLevel`), listed by `GET`, removed by `DELETE`; at most 32, in `orchestration/lineups.json`. It
names no harness, since an agent keeps its own, and saving one changes nothing. Switching is the
client's work: Settings → **Agents** shows each agent whose model or level would change, and **Apply**
saves those agents one by one through `/api/bots/:id`, so each change is a version that can be restored.
The native awui-serve only; the web hides both lists on a server without them.

## Handing a task over

`delegate_task` with `replaces` (a task id of this chat) stops that task and starts this one in its
place, for work that went to the wrong agent. The new brief is the caller's, so it can say what the first
one got wrong. The place it frees counts, so a chat at its limit can still hand work over, and a launch
the limits refuse stops nothing. It works only when the first task left nothing behind in the shared
project: it was read-only, or had its own worktree. Otherwise it is refused `unsafe_replace` and the
caller is told to cancel, look at the tree, and delegate what is left. (The Node server records no
access, so there only a worktree task can be handed over.) Work is handed over once: a task that
replaced another, or was replaced, answers `already_replaced`.

## Routine proposals

`routine_propose` is how a chat's agent asks for a standing routine. A person answers one **Add a
routine?** card on the chat that raised it: the schedule, whose routine it becomes, and the whole
prompt are on the card. **Accept** creates the routine switched off, **Accept and turn on** creates
it enabled, **Edit** raises an input card prefilled with the prompt and creates the routine switched
off with the edited text, and **Decline** creates nothing. It is created through the same save as
`PUT /api/routines` — the dialog's own cadence check, stale bot and room ids, and the caps — so the
routine is an ordinary one the Routines dialog lists, switches off, edits, and deletes. The model
creates nothing itself, and a routine cannot run before a person has accepted it. Nothing is ever
auto-answered: an unanswered card stays pending on its chat (re-raised when the thread reopens) and
at most three wait on one chat. Only the chat that raised the card answers it (matched by harness
session too); a second answer sees the first. A thread may name only its own bot — a routine runs
unattended as a bot, so another bot's profile is refused (`not_your_bot`) — or a room, never both;
a chat with no bot of its own names none. A credential-shaped prompt or edit is refused with a
reason that names the keychain, and no card is raised for it. Proposals persist in
`orchestration/routine-proposals.json`; a routine that failed to create says why on the card and to
the parked call, and no routine exists either way. An Edit's free text is a write: that answer needs
`boards.manage` as well as `chat.approve`, like a memory edit's.

| `resident_agent` | optional `name` (1–80 lowercase chars; required to create/query a purpose), `profile`, `workspaceId`, `prompt` (≤32 000 chars, required on first use), `note` (`key`,`text` ≤4 000), `forget` | yes |

`resident_agent` names one ordinary native harness session for repeated responsibility. Its transcript stays with the harness; `residents.json` stores its id and bounded auxiliary notes. `note` adds a small fact for future continuity; `forget` removes it alone. Calls to a live busy session are refused rather than silently creating another writer.

`(calling session, purpose)` is the identity. A separate owner can also request `reviewer`; it opens a distinct native session and cannot read this owner's notes. When the original caller reopens or resumes after disposal or restart, the harness's actual native session comes back. No arbitrary session switch is selected merely from a declared name.

`completionGroup` on `delegate_task` (≤128 chars) delays the group's report until every named member settles. It is the same durable wake with bounded content, but holds earlier partial results until the last task; non-member reports keep their normal timing and semantics.

`tasks.json` and `residents.json` have identity/result pointers only: at most 24 notes per caller-purpose (≤4 KiB each), filtered for credential-shaped content on save and load. Redaction is a defensive filter, not a blanket secret-detection guarantee; never rely on it to safely input secrets. This supplement lives outside the native transcript, never replaces it.

## Skills
Three skills turn the tools into common habits. Each is plain markdown under `skills/` at the
repo root — `council`, `advisor`, `handoff` — and each is written for an agent in any harness to
follow using only the tools above. Nothing is installed into a harness's own skill folder.

| Skill | Asks for | What it does |
|---|---|---|
| `council` | "council this diff", "put three models on it" | `list_profiles` for three providers, three `delegate_task` calls in one turn (role `review`), `thread_wait` on all three, one merged verdict, and at most one more round carrying the briefs, the verdicts, and the objections. It stops when all three approve or round 2 ends, and its score table says "no score" rather than inventing one. |
| `advisor` | "ask an advisor", "what would another model say" | one `delegate_task` (role `review`) with a self-contained brief ending `Review only. Change nothing.`, then the answer reported with the model that gave it. |
| `handoff` | "hand this to a fresh agent" | a zero-context briefing built from the `task_status` and `thread_read` records plus the current state — goal, done, decisions, files, next steps, pitfalls — delegated as a new chat. |

How an agent gets those words depends on the harness. Claude Code, Codex, and DeepSeek Harness
receive them as **MCP prompts** from the same `awui-orchestrate` server that carries the tools
(`prompts/list` and `prompts/get`), backed by `GET /api/orchestration/prompts`, which serves
`skills/<name>/SKILL.md` itself; the compiled binary embeds the same three files, so a packaged
awui offers them too. Grok Build gets that server too, as an ACP stdio entry on the session.
Pi and omp have no prompt mechanism, but their chats carry awui's token in the environment, so the guidance
names each skill with the words that call for it and tells the agent to read one with
`curl -s -H "X-Awui-Orch-Token: $AWUI_ORCH_TOKEN" "$AWUI_ORCH_URL/prompts?name=council"` (the same words, one
skill, an unknown name answers `invalid_request` and lists the three). The same sentence goes to every harness,
since the guidance is one text.

| Harness | How the skill reaches the agent |
|---|---|
| Claude Code, Codex, DeepSeek Harness | MCP prompts from `awui-orchestrate`; named in the guidance |
| Grok Build | the same server as an ACP stdio entry; shown only if Grok's client lists prompts |
| OpenCode | MCP prompts from its per-chat `awui-o-<id>` server, where its client shows them |
| Pi, omp | named in the guidance; read with the `curl` above |
| Hermes | no awui tools in a chat yet: read `skills/<name>/SKILL.md` or paste it |

Whether a client shows MCP prompts as commands is **unverified** except for Claude Code, which
documents them; Codex, DSH, and Grok may only expose them programmatically. Pi and omp have a
tools-only extension API and no prompt mechanism, OpenCode gets the prompts from that same
server but shows them only where its own client does, and Hermes has no tools of awui's in a
chat yet — there the skill is a file: ask the agent to read `skills/council/SKILL.md` and
follow it, or paste the text in. The file and the prompt are one source, so they cannot drift.

## Reading a child's chat

`thread_read` answers with a page of the child's own chat: `{ task, items, truncated }`, its items
oldest first, plus the same page as the text a model reads. The page counts from the newest item
backwards — `limit` (default 40, at most 200) caps it, `before` skips that many of the newest — so a
parent pages back through a long run. Each item's text goes through the same 16 KB bound the server
puts on tool output, image references are dropped (the image count stays), and the page stops before
the rendered text passes 24 000 characters; `truncated` says more is left, and the text names the
`before` value that reads it. A child chat that was closed or reaped is read from the harness's own
session file when the harness can read one; otherwise the answer carries what the task record holds
and says the transcript needs the chat reopened.

`thread_send` talks back to that chat: `{ queued, state }`, where `queued` is `steered` when the
message went into the run the child was in (its harness supports steering) or `sent` when it became
a prompt of its own, a follow-up while the child is busy. A task that had reported its result goes
back to `working` with a fresh generation — so nothing from the old run can answer for the new one —
and is watched again: one result per settle. A child whose chat was closed answers
`task_not_running`; a harness that will not take the message answers `cannot_send`.

## In the web UI

A parent's tasks are drawn above its composer, in the status island's Activity (`DelegatedTasks.tsx`): one row per
task with a chip for how it stands (*Working*, *Waiting*, then the outcome), the title, the agent
running it (`harness · model · role`), a clock, **Open** (the child chat beside the parent, or in its
own tab on a phone) and **Cancel**. A task waiting on an answer says which question, by its title
only. The rows come from the chat's snapshot and are kept current by its `task` events, so nothing
polls; a reopened parent gets them back from the records, matched by its harness session.

A delegated child carries a *Delegated by …* chip in its header (`LineageChip.tsx`), which opens the
parent. The chip is the only mark of provenance: the child is an ordinary chat in every other way —
in the sidebar, in search, in the tab strip.

## A delegation

In the command palette, Work → **Worker plan…** edits the browser or Rune's lead/worker
proposal. Saving is free; only **Confirm and start workers** starts delegated work.

`delegate_task` returns at once with the task's id and the child chat's id; the work runs in
the background. The child is an **ordinary chat**: it is listed, openable, searchable, and
resumable like any other, and it shares the caller's working tree (the tool's description
says so, and the caller is told to keep its own edits out of the child's way). It carries a
*lineage*: which task started it, which chat started that, and its depth. A delegated child
of an agent is one level deeper than its parent; a grandchild is depth 2 and may not
delegate again, because depth is what multiplies cost.

`delegate_task` also takes a harness, a saved bot `profile` (its harness, model, and
permission mode), `model`, `thinkingLevel`, `permissionMode`, `role` (a saved role's id brings that role's harness, model and access; any other name, or a role named beside an explicit `harness`, `model` or `thinkingLevel`, is only a label, so saved roles never stop direct delegation), `title`, a
`workspaceId` (an *open* project by id, never a path), `notify` (`wake` by default: the parent
is woken with the result), `clientRequestId` (a repeat returns the same task instead of
spawning a second child), and `writeScope` (see below).

On the native server, local workers use Codex Auto or Claude Don't Ask by default.
Don't Ask denies actions that rules do not allow. When the parent already has unrestricted
access, an unscoped writable child can inherit it through Codex Full access, Claude
Skip all permissions, omp YOLO or Grok Always approve. A read-only launch keeps its
harness restriction. Other harnesses use their native defaults. A pending approval or
question appears in the parent with an Open button for answering in the child's chat.

On the Node reference server, a child inherits the caller's permission mode. An explicit one must rank at or below the
caller's own by the caller's own harness ordering (broadest last); a mode the caller does not
have cannot be ranked and is never granted. A read-only harness (`awui`) cannot host a child,
but any Awui chat may delegate to agents on any harness while its own write and exec tools stay denied.

## Write scopes

A delegated task can be held to a **write scope**: an optional list of project-relative globs
(`src/**`, `tests/**`, `**/*.test.*`) its file writes must match, plus a private scratch dir it
alone was given. The guard (`orchestration/scope.ts`) judges every tool write and every harness
permission request against it, so a worker's edits stay inside its assignment.

- **The scratch dir** is `<project>/.awui/scratch/<taskId>`, inside the control folder the
  agent's own file listings skip. A write there is always allowed, scoped or not.
- **A pattern holding `..`** is refused before any work starts (`bad_scope`): a resolved path
  never contains one, so such a pattern could only ever be dead weight the model trusts in vain.
  A relative path's `..` segments are still resolved against the project, so `src/../notes.md`
  is judged as `notes.md` — traversal cannot sneak past the glob.
- **With no globs**, the worker may write anywhere inside the project; a path resolving outside
  the project is still refused.
- **A bot on a harness without permission modes** gets a write scope and worktree isolation by
  default: delegating to one without naming either runs the child in its own managed checkout
  with the whole worktree as its scope, and applying its work stays review-gated. A scope or
  isolation the caller names still wins.
- **A path is judged where it really lands.** The deepest part of it that exists is resolved
  through every symlink before the globs are matched, so a worker's own `ln -s / src/out` cannot
  carry a write out of the project under a name the scope allows; a link that stays inside is
  fine, and a path with no existing ancestor is judged as written.
- **Repo moves are refused outright**, in the tool call and in a permission request's words: the
  command is read as words, the first non-option word after `git` is its subcommand, and global
  options with values (`-C <dir>`, `-c key=value`, `--git-dir=<dir>`) are skipped the way git
  skips them. `commit`, `push`, `pull`, `fetch`, `merge`, `rebase`, `revert`, `branch`,
  `checkout`, `switch`, `tag`, `cherry-pick`, `reset`, `restore`, `clean`, `stash`, `am`,
  `apply`, `rm`, `mv`, `update-ref`, `symbolic-ref`, `worktree`, `remote`, `submodule`,
  `filter-branch`, and `filter-repo` are moves, as are `gh pr create|merge|close|reopen|ready|edit`.
  Reads (`git status`, `git diff`, `git log`, `git rev-parse`, `gh pr view`, `gh pr checks`) and
  staging (`git add`) stay allowed: the guard refuses what moves history, a branch, the remote,
  or a worktree, and it never claims a shell command it did not read.

**How it is enforced.** The assignment contract travels inside the brief between the
hidden-envelope markers (the same markers Board consultations use, escaped in the brief first so
a quoted contract is read as quoted) — a machine-readable payload the worker reads as a contract
rather than prose. On top of that, two halves, declared honestly per harness:

- **Prevent** (a harness whose `supportsInteractiveRequests` is declared): the harness raises
  its own permission request before a write, and awui answers **Deny** on an ask the scope
  refuses — before the tool runs. The child is told what was blocked and why, so it can re-plan
  inside its assignment; the task's record counts the blocked write.
- **Detect** (every harness whose tool events awui watches): a write that landed (or errored)
  outside the scope is seen in the settled tool row and reported. The wording says
  *"reported, not blocked"*, because it was: the record never claims a universal guarantee
  across harnesses that cannot pre-empt writes.

The guard lives as long as the run it was armed for. A task revived with `thread_send` after it
settled is armed again with the same scope before the follow-up goes out, so a worker's second run
is judged and counted exactly as its first was.

A harness that can only detect reports alone and honestly; the parent's `task_status` and
`thread_read` answers carry the counts either way:

```
[write scope: src/** · 1 out-of-scope write (1 blocked, 0 landed)]
```

**How a task ends.** One watcher per running task follows the child's stream. A child that
goes idle (or errors) with nothing pending is finished: `done` or `failed`, with its last
answer bounded to 4 000 characters. A child that raises a **question** becomes
`waiting_for_user` and a parent's `thread_wait` returns at once with the question's title. An
**approval** also ends the wait on the native server. The Node server keeps waiting
while the user sees the approval card. A
child's ordinary `done` or `error` push note is suppressed — the parent agent is told instead — but
a question's note still goes out, since the user is the only one who can answer it. A child whose
own delegates are still running is `waiting_for_children`, not finished. `task_cancel`
stops the task's whole subtree: depth first, every live task its child chat started (and theirs,
down to the delegation cap) is stopped before the chat that started it, each awaited with the
same five-second cap, then the task's own chat is aborted and closed when nobody is watching. It
is idempotent — a second cancel returns the same record — and a child that will not stop in five
seconds answers `cancel_timeout` (504) while the record still says the task was cancelled, so a
partial stop is never reported as a clean one. A chat a user has open is never closed out from
under them.

**Finish delivery.** A parent agent that did not wait for its child is woken with the result. On a
terminal state (`done`, `failed`, or `interrupted` by a restart) with `notify: "wake"`, the task's
wake ledger gets a `pendingSince` — written to the record *before* anything is sent — and reports
queued for the same parent within 2 500 ms flush as **one** prompt, so a council's three results
arrive as one message. The prompt is bounded (6 000 characters in all, the child's final answer
4 000 of them) and looks like this:

```
[awui delegate ab12 · done · pi · 4m12s]
"Parser review"
Echo: the lexer table is fine; the parser's recovery path is not.
thread_read("ab12") for more; thread_send("ab12", …) to continue it.
```

It is delivered as a **steer** while the parent runs, a **follow-up** when the parent holds a
question of its own (a steer would be lost), and an ordinary prompt when the parent is idle. A
result the parent read itself — `thread_wait`, `task_status`, or `task_cancel` returned it — is
never delivered: the ledger records the read instead (`skipped`). A cancelled task is never
reported back, because the parent is the one who stopped it. A parent that is not open keeps its
reports: they are delivered when it next opens or resumes, once.

Delivery is **at-least-once**: a crash between the send and the stamp can deliver the same report
twice. That is the right trade for a result the parent waits on, and why a report is one bounded
message rather than a stream. A report the parent would not take is retried twice, then marked
`skipped` with the reason, so nothing spins.

**Wakes are budgeted.** `wakeParents: false` turns delivery off: a finished task's report is marked
`skipped` as `wakes are off` and nothing is sent. With wakes on, `maxWakesPerHour` caps the wake
prompts one parent receives in an hour (a prompt carrying three reports counts once); past it, its
reports are marked `skipped` as `wake budget used up`. Neither silences the result itself:
`task_status`, `thread_wait`, and `thread_read` answer exactly as before, and the task's record says
why the parent was not woken.

**Calls are budgeted too.** `callsPerMinute` is a sliding one-minute window per calling chat on
`POST /api/orchestration/call`, whatever the tool. Over it, the call answers `too_many_calls` (429)
with how long to wait, so a looping agent gets a clear answer instead of an unbounded run of
delegations.

## Review-gated integration

"Completed" is not "reviewed". `delegate_task` with `isolation: "worktree"` runs the child in its
own managed worktree of the project (`.awui/worktrees/task-…`, seeded like any managed tree, on
its own `awui/…` branch) instead of the caller's shared working tree, so its edits cannot collide
with the caller's. The fork point — the project's HEAD when the worktree was created — is recorded
on the task. A task that shared the tree (the default) has nothing to review: its edits landed in
the caller's own working tree, where the caller already sees them.

When an isolated worker settles `done`, its work becomes a review record
(`$XDG_STATE_HOME/awui/orchestration/integration.json`, mode 0600): the worktree, its branch, the
fork point, and the lead checkout's HEAD as it stood then. The task's row and the `task_review`
tool answer say **unreviewed** until a person decides. The person applies or discards from the
chat's task panel (`POST /api/chats/:id/tasks/:taskId/review` with `decision`, `note`, and the
record's own `workspaceId`); both the decision and `POST .../unreview` go through the chat's
ownership check, and a decision naming a different project than the record answers
`409 wrong_workspace` before anything is written. `POST .../unreview` puts a decision back so a mis-taken one can be taken
again: a discard left the worktree untouched, so it is cleared outright, and an applied review is
undone by reversing the very patch it wrote — the same bytes read back from the worker's tree and
applied backwards. That inverse holds only while both recorded heads still stand and the lead
checkout still holds exactly that patch (`git apply --reverse --check`); a committed, edited, or
otherwise changed checkout answers `heads_moved` or `changed_since_apply` and keeps the record, the
worktree, and every file as they were. Nothing is reverted behind a person's back: the undo is one
explicit request, and the worktree still has the work to apply again.

An **apply** puts the worker's diff against the fork point into the lead checkout's working tree,
unstaged, and only while both recorded heads still stand: the lead checkout at the recorded head,
and the worker's branch at the fork. It is the same patch a race's apply writes — a clean lead
checkout, fixed diff options (so the checkout's own `diff.noprefix` or a textconv driver cannot
move a new file), and the patch carried as bytes. A worker must not commit, so its new files stay
untracked, and the patch is built through a throwaway git index so it carries them: the worker's
own index, status, and visible files are never touched. Nothing is committed, pushed, or moved; the
branch stays as it was. A **mismatched head refuses before anything is written** (`lead_moved`,
`worker_changed`) and keeps the worktree with an actionable sentence: merge or cherry-pick by
hand, then discard the record. No work is ever erased by a stale state.

**Cleanup refuses unreviewed modifications.** `POST .../review/cleanup` takes a settled worker's
worktree and branch only after a decision exists on the record — an unreviewed worktree answers
`unreviewed` and stays, however clean or dirty it is. A reviewed tree's uncommitted work is
exactly what the person reviewed (the panel's diff route shows it), so a settled record removes
behind that guard; git's own refusals (a lock, a nested checkout) keep the tree, and `-d` refuses
a branch whose commits the lead lacks, so no committed work is lost. An applied record's forced
removal is checked first: every untracked, non-ignored file in the worker's tree must be in the lead
checkout too, or the cleanup answers `unapplied` and keeps the tree — a file the apply never carried
(a record applied before the patch carried untracked files, or one the worker added afterwards) is
work a `--force` removal would otherwise delete.

## The task record

Records live in `$XDG_STATE_HOME/awui/orchestration/tasks.json` (mode 0600, written whole
through a checked temp-and-rename: a write that fails rejects, so a delegation whose record
never landed cannot report success). At most 200 are kept; terminal rows older than a week
are pruned, then the oldest terminal rows. A malformed row is dropped rather than refusing
the file, because the child's harness session is the source of truth: losing a row loses the
parent's pointer to work that still exists. A task names its two chats both by chat id and
by harness session id, because a chat id is minted on every open: a reopened child keeps its
lineage chip and a reopened parent its panel. A server restart marks every unfinished task
`interrupted` with the reason and queues its report again (`notify: "wake"`), so the parent learns
when it next opens; nothing is resumed automatically, and the child's session is still there to
resume by hand.

## Limits

One call's own bounds are fixed (they are what a model can ask for in one message); the delegation
caps come from `config.yml` and are read again while the server runs, so a change applies without a
restart. The Settings dialog's **Agents delegate to other agents** switch is `enabled`.

```yaml
orchestration:
  enabled: true             # false: no agent is given the tools at all
  maxChildrenPerChat: 4     # tasks one chat may run at once
  maxTasksPerChat: 32       # tasks one chat may ever start (finished ones count)
  maxLiveTasks: 12          # tasks this server runs at once, across chats
  maxDepth: 2               # 2 lets a child delegate once, and stops at grandchildren
  taskWallClockMs: 2700000  # 45 min: a task still working is stopped and recorded failed
  wakeParents: true         # wake a parent's agent with a finished child's result
  maxWakesPerHour: 20       # wake prompts one parent may receive in an hour
  callsPerMinute: 60        # tool calls one chat may make in a minute
  dailyBotCostMax: null       # dollars all bots may spend per UTC day before new work stops
  dailyBotInvocationsMax: null # room runs plus delegated tasks per UTC day before new work stops
  allowedModels: [pi/local2/**, claude/sonnet] # allowed harness/provider/id globs; [] allows none
  deniedModels: [pi/local2/huge] # denied wins over allowed; * stays in a segment, ** crosses /
  prTools: ask               # ask: pr_create and ci_rerun raise an approval card first; auto: they act at once
```

| Limit | Default | Where |
|---|---|---|
| Brief or follow-up | 32 000 characters | fixed |
| Tasks waited on at once | 4 | fixed |
| A wait's own duration | Native 25 000 ms at most, Node 55 000 ms by default and 110 000 ms at most | fixed |
| Profiles listed, models per harness, values per model option, permission modes per harness | 64, 64, 16, 16 | fixed |
| Delegation depth | 2 (a grandchild may not delegate) | `maxDepth` |
| Children per chat | 4 | `maxChildrenPerChat` |
| Tasks per chat | 32 | `maxTasksPerChat` |
| Live tasks server-wide | 12 | `maxLiveTasks` |
| A task's wall clock | 45 minutes | `taskWallClockMs` |
| Tool calls per chat per minute | 60 | `callsPerMinute` |
| Wake prompts per parent per hour | 20 | `maxWakesPerHour` |
| All bots' dollars per UTC day | no cap | `dailyBotCostMax` |
| All bots' invocations per UTC day | no cap | `dailyBotInvocationsMax` |
| Model glob rules per list | 64 rules, each 512 characters | `allowedModels`, `deniedModels` |
| The PR tools' outward writes | `ask` | `prTools` |

**Model ceiling.** `allowedModels` and `deniedModels` are full-string globs on the canonical
`harness/provider/model` key. `*` and `?` stay inside one `/` segment; `**` crosses it. An unset
allowlist permits all models, an empty one none. Denial always wins. A bare harness resolves its
actual default model through the catalog before it is judged. Both `delegate_task` and
`resident_agent` answer `model_not_allowed` (403) with the bounded allowed alternatives before any
chat is started. A named agent is refused at use time, including a reopen after a
policy change, never silently swapped to another model. No per-model hint text is interpreted.


**Spend caps.** Beside the delegation counts above, three budgets stop new bot work without
touching work already running: a bot's own `maxCost` (dollars, USD) and `maxInvocations` on the
bot profile, a room's `maxCost` beside its invocation budgets, and the daily all-bots caps above.
Every cap counts one UTC day, from midnight: a bot's own runs and delegated tasks, its tagged
threads (a Start-a-task chat or a resident counts as a run, and its usage joins the total), and —
for the all-bots caps — every bot's room runs and delegated tasks. A plain chat's delegation is
not bot work and is never stopped by a bot cap. The same counter answers the room path and the
delegate path, so one cap trips at one figure wherever the work starts. A dollar cap never trips
on unpriced usage — the invocation cap is what stops an unpriced harness — and every cap is unset
(no cap) by default, so existing users are not blocked. A hit budget refuses the new delegation or
room turn, and posts one Needs-you line per budget per UTC day (*Budget hit … Raise budget or
Stop*): on the delegating bot's thread, or in the room, with **Raise budget** opening that bot's
or that room's editor at its caps. The line is news, not a lock: new work stays refused until a
cap is raised, and the running child or the active turn settles on its own. A room's turn checks
caps only for the members it addresses directly; a consulted member runs inside the turn, bounded
by the turn's own wall clock. Routine budgets wait for a later phase; the runner already takes a
`budgetGate` hook for them.

A number out of range, or an unknown key in the block, stops the server with the key named, like
every other setting.

**The wall clock.** A task still `working` after `taskWallClockMs` is stopped the way a cancel stops
it — its subtree first, then its own chat with the five-second cap — and recorded `failed` with the
error `wall clock exceeded (45m)`, so the parent can tell it from a cancel it asked for; a
wake-notified parent is told. The timer is per task, unref'd, cleared when the task settles, and
started again by a `thread_send` that revives it. A task a restart marked interrupted is not
running, so it is never timed, and one waiting on you or on its own children is not the clock's
business.

## Error codes

All are `ChatError`s with the status shown, answered in the bridges' envelope
(`{ ok: false, code, message }`). The codes are one typed union
(`OrchDenialCode`, in `orchestration/types.ts`), so a typo in a code is a
compile error; the human sentence always rides beside the code. Over the HTTP
MCP endpoint a refusal is a JSON-RPC result with `isError: true`, the text
reading `code: message`, and the same pair as `structuredContent`
(`{ ok: false, code, message }`) for an agent that tests the code rather than
parsing the words:

| Code | Status | When |
|---|---|---|
| `orch_off` | 404 | this server is not wired for orchestration, or `orchestration.enabled` is false |
| `bad_orch_token` | 401 | no live chat holds that token |
| `orch_token_expired` | 401 | the chat's 12 hours are up; restart the chat |
| `unknown_tool` | 400 | no tool by that name (or not served yet on this server) |
| `invalid_request` | 400 | arguments failed the tool's schema |
| `unknown_workspace` | 404 | `workspaceId` is not an opened project |
| `unknown_task` | 404 | no task with that id |
| `not_your_task` | 403 | the task belongs to another chat |
| `store_failed` | 500 | the task record could not be written, so nothing started |
| `unsupported` | 400 | that harness has no permission modes |
| `bad_scope` | 400 | a `writeScope` pattern holds `..`; name paths inside the project |
| `caller_read_only` | 403 | a chat in a plan or read-only mode asked for work that writes, here or on a linked computer |
| `not_your_bot` | 403 | `routine_propose` named a bot other than the caller's own |
| `not_top_level` | 403 | `role_propose` from a delegated child, a bot's thread, or a hidden chat |
| `invalid_role` | 400 | a role that Settings would refuse, or a role name the config does not hold |
| `delegated_caller` | 403 | a delegated worker may not schedule a heartbeat; the chat that delegated it can |
| `mode_escalation_denied` | 403 | a permission mode broader than the caller's own |
| `model_not_allowed` | 403 | the target model is denied or outside `allowedModels`; alternatives are named |
| `max_depth` | 429 | the caller is already as deep as delegation goes |
| `too_many_tasks` | 429 | a per-chat, per-server, or depth cap |
| `too_many_proposals` | 429 | three routine proposals already wait on this chat's answer |
| `too_many_calls` | 429 | this chat went past `callsPerMinute`; the message says when to retry |
| `unknown_harness` | 422 | no such harness |
| `harness_unavailable` | 422 | that harness cannot start right now |
| `unknown_profile` | 422 | no such bot profile |
| `workspace_unsupported` | 422 | the harness cannot open that project |
| `task_not_running` | 409 | the task is not in a state this call applies to, or its chat is closed |
| `cannot_send` | 409 | the child chat cannot take that message |
| `no_pr` | 404 | no pull request by that number, or on the current branch |
| `no_watch` | 404 | this chat holds no PR watch by that URL (or none at all) |
| `no_failure` | 409 | no failing check to read or re-run by that name on that PR |
| `cancel_timeout` | 504 | a cancelled task's chat did not settle within five seconds; the record still says cancelled |
| `already_replaced` | 409 | the task `replaces` names was already handed over once |
| `unsafe_replace` | 409 | that task could write in the shared project, so it may have left changes there |
| `unknown_recipe` | 404 | no saved recipe has that name |
| `invalid_recipe` | 400 | a blank has no value, or the steps make no valid plan |

## At-least-once

A report is written *pending* before the parent is woken, so a crash in that window retries it on
the next start, and a crash between the send and the stamp can deliver the same report twice. A
reopened parent gets whatever is still queued once. That is the trade for a result the parent is
waiting on, and it is why a report is one bounded message rather than a stream. `task_status` and
`thread_wait` are always the exact answer; a repeated wake only repeats what they would say.
