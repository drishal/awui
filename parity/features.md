# Rust port parity

One row per feature: the TypeScript source, the Rust crate/module that carries
it, the contract cases that prove it, and its status. "Unported" means the route
answers 501 `not_implemented` on this machine after its own guards and body
validation (the shared gate in `awui-http::app::unported_response`).

## Carried

| Feature | TS source | Rust | Contract | Status |
|---|---|---|---|---|
| Wire types, endpoint file, health | `shared/desktop.ts` | `awui-proto::desktop` | `01-static` | done |
| Environment + config.yml | `config.ts`, `user-config.ts` | `awui-core::config`, `user_config` | `01-static`, `02-auth` | partial: keys this port does not read yet are ignored |
| State files (JSON, temp+rename, 0600) | `state-file.ts` | `awui-core::state` | `02-auth` | done |
| Theme scheme, boot theme, theme.yml | `theme.ts`, `shared/theme-scheme.ts` | `awui-core::theme` | `01-static`, `10-audit-limits` | done (library writes later) |
| Machine pressure | `pressure.ts` | `awui-core::pressure` | `01-static` | done (no overview note) |
| Bind rules, owner lock, server.json | `index.ts`, `shared/desktop.ts` | `awui-serve` | `01-static`, `02-auth` | done |
| Static web, cache rules, compression | `static-web.ts`, `compress.ts` | `awui-http::assets`, `static_web`, `compress` | `01-static`, `09-audit`, `10-audit-limits` | done |
| Host trust, Origin, local rule | `security.ts` | `awui-http::security` | `02-auth`, `09-audit` | done |
| Password sign-in, cookie, lockout | `security.ts`, `auth.ts` | `awui-http::security`, `app` | `02-auth` | done (salt from the install secret) |
| Signed-out list | `security.ts` | `awui-http::security` | `02-auth` | done |
| Tailscale Serve headers | `security.ts` | `awui-http::security` | `02-auth` | done |
| Invitations / grants | `grants.ts` | `awui-http::invites` | `02-auth` | done |
| Bootstrap | `app.ts` | `awui-http::app` | `02-auth` | partial: harness statuses empty of models, no model prefs or profiles |
| Settings read/write, restart | `settings.ts` | `awui-http::app`, `awui-core::settings_edit` | `02-auth`, `08-core-routes`, `10-audit-limits` | partial: UI keys, port/host/auth; normalizer and launch editors later |
| Route table, body validation, guards | `app.ts` | `awui-http::route_table`, `app` | `05-validation`, `04-local-only` | every route answers its guards; unported work answers 501 |
| Idempotency | `idempotency.ts` | `awui-http::idempotency` | `06-idempotency`, `10-audit-limits` | done (wait/409, no 5xx, raw-body digest as TS) |
| Workspaces | `workspaces.ts` | `awui-core::workspaces` | `03-guests`, `08-core-routes` | done (direnv, worktrees later) |
| Project files, file view, search, upload | `project-files.ts`, `file-view.ts`, `project-search.ts`, `project-upload.ts` | `awui-core::project` | `08-core-routes`, `10-audit-limits` | done (listed + realpath + O_NOFOLLOW, 512 KB, upload base name) |
| Git status | `git-status.ts` | `awui-core::project` | `08-core-routes` | done |
| Saved prompts | `saved-prompts.ts` | `awui-core::saved_prompts` | `08-core-routes` | done |
| Fake adapter | `harness/fake.ts` | `awui-harness::fake` | many | partial: echo, tool, big, silent, fail (no approvals, forms, subagents) |
| Chat engine | `chats/chat.ts` | `awui-harness::chats` | `03-guests`, `06-idempotency`, `07-sse` | partial: items, event log, snapshot, status, fork, SSE; no rewind/compact/queue |
| Chat, room, overview, terminal streams | `app.ts`, `overview-events.ts` | `awui-http::app`, `terminal` | `07-sse`, `09-audit`, `10-audit-limits` | chat done, `?z=1` gzip included; overview carries live session rows; room stream is a snapshot + heartbeat |
| Terminal PTY | `terminal.ts` | `awui-http::terminal` | `07-sse`, `10-audit-limits` | done (bytes + 1 MiB replay, 5 per workspace, 30/min; no 60 s afterglow sweep) |
| Guests | `guests.ts` | `awui-http::guests` | `03-guests`, `09-audit`, `10-audit-limits` | done (chat links; release does not resume a closed session) |
| Bots and rooms | `boards/` | `awui-http::boards` | `07-sse`, `08-core-routes` | partial: profiles, rooms, usage; no turn engine |

## Not ported (routes answer 501 after their guards)

Chats' rewind/compact/queue/config, side chats, handoff, checkpoints, review
threads, attribution, pastes, plans, PR watches/stacks/worktrees, GitHub writes,
races, tasks review, MCP inventory detail, harness marks, ACP registry, mesh,
routines, heartbeats, notifications/VAPID, page guests, devices, render/HTML
pages, the normalizer, provider settings, and every harness adapter except the
fake.

## Measured (2026-12-06, this box, same temp state)

Both servers ran with `AWUI_HARNESSES=fake` (no CLI probing), a fresh temp
state and config folder, `WORKSPACE_ROOTS=/tmp`, one process, port 4820/4823.

| Metric | Rust `awui-serve` (release) | `node dist/server/server/index.js` |
|---|---|---|
| Stripped release binary | 10.59 MiB (11 102 128 B) | n/a (the shipped TS is the 131 MiB Bun binary) |
| Cold start to `/api/health` | 9 ms | 613 ms |
| Idle PSS, 30 s window | 4.6 MB (4 560 kB) | 156 MB (156 303 kB) |
| Idle RSS | 6.8 MB | 180 MB |
| Idle CPU, 30 s | 0 ticks | 1 tick |

Targets (plan v2 §10.9): idle PSS ≤ 80 MB, binary ≤ 25 MB, cold start ≤ 200 ms.
With the real harnesses enabled, the TypeScript server also spends 1.9–3.0 s
probing each CLI before it listens; the Rust port has no adapters to probe yet.
