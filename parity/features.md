# Rust port parity

One row per feature: the TypeScript source, the Rust crate/module that carries
it, the contract cases that prove it, and its status.

| Feature | TS source | Rust | Contract | Status |
|---|---|---|---|---|
| Wire types, endpoint file, health | `src/shared/desktop.ts` | `awui-proto::desktop` | `01-static` | done |
| Environment + config.yml | `src/server/config.ts`, `user-config.ts` | `awui-core::config`, `user_config` | `01-static`, `02-auth` | partial (keys this port does not read yet are ignored) |
| State files (JSON, temp+rename, 0600) | `state-file.ts` | `awui-core::state` | `02-auth` (server.json, signed-out.json, invites.json) | done |
| Theme scheme, boot theme, theme.yml | `theme.ts`, `shared/theme-scheme.ts` | `awui-core::theme` | `01-static` | done (library routes later) |
| Machine pressure | `pressure.ts` | `awui-core::pressure` | `01-static` | done (no overview note yet) |
| Bind rules, owner check, server.json | `index.ts`, `shared/desktop.ts` | `awui-serve` | `01-static`, `02-auth` | done |
| Static web, cache headers, compression | `static-web.ts`, `compress.ts`, `embedded.ts` | `awui-http::assets`, `static_web`, `compress` | `01-static` | done |
| Host trust, Origin, local rule | `security.ts` | `awui-http::security` | `02-auth` | done |
| Password sign-in, cookie, lockout | `security.ts`, `auth.ts` | `awui-http::security`, `app` | `02-auth` | done |
| Signed-out list | `security.ts` | `awui-http::security` | `02-auth` | done |
| Tailscale Serve headers | `security.ts` | `awui-http::security` | `02-auth` | done |
| Invitations / grants | `grants.ts` | `awui-http::invites` | `02-auth` | done (no UI routes yet) |
| Bootstrap | `app.ts` | `awui-http::app` | `02-auth` | partial (harness statuses, model prefs, profiles) |
| Settings read | `settings.ts` | `awui-http::app` | `02-auth` | partial (values subset; PUT/restart missing) |
| Workspaces | `workspaces.ts` | `awui-core::workspaces` | `03-guests` | done (direnv, uploads, worktrees later) |
| Harness events, status, capabilities | `harness/types.ts` | `awui-harness::types` | `03-guests` | partial (fake only) |
| Fake adapter | `harness/fake.ts` | `awui-harness::fake` | `03-guests` | partial (echo, tool, big, silent, fail) |
| Chat engine | `chats/chat.ts` | `awui-harness::chats` | `03-guests` | partial (items, log, snapshot, status, SSE) |
| Sessions / harnesses routes | `app.ts` | `awui-http::app` | `03-guests`, `08-core-routes` | partial (search, browse, preview, resume command) |
| Guests | `guests.ts` | `awui-http::guests` | `03-guests` | done (chat links; pinned pages later) |
| Machine-only gate | `app.ts` | `awui-http::app` | `04-local-only` | done |
| Route table and body validation | `app.ts` | `awui-http::route_table`, `app` | `05-validation` | every route answers its guards and validation; unported work answers 501 |
| Fork, presence | `chats/chat.ts`, `app.ts` | `awui-harness::chats`, `awui-http::app` | `06-idempotency` | partial |
| Idempotency | `idempotency.ts` | `awui-http::idempotency` | `06-idempotency` | done |
| SSE (overview, rooms, chat, terminal) | `app.ts` | — | — | not started |
| Project files, file view, search, upload | `project-files.ts`, `file-view.ts`, `project-search.ts`, `project-upload.ts` | `awui-core::project` | `08-core-routes` | done (binary file previews later) |
| Git status | `git-status.ts` | `awui-core::project` | `08-core-routes` | done |
| Settings write, restart | `settings.ts` | `awui-core::settings_edit` | `08-core-routes` | partial (UI keys, port/host/auth; normalizer and launch editors later) |
| Saved prompts | `saved-prompts.ts` | `awui-core::saved_prompts` | `08-core-routes` | done |
| Bots and rooms | `boards/` | `awui-http::boards` | `07-sse`, `08-core-routes` | partial (profiles and rooms; turn engine later) |
| Terminal PTY | `terminal.ts` | `awui-http::terminal` | `07-sse` | done (bytes + 1 MiB replay; no server-side VT) |
| Overview and room streams | `overview-events.ts`, `boards/events.ts` | `awui-http::app` | `07-sse` | partial (snapshot + heartbeat; live deltas later) |
| Chat engine | `chats/chat.ts` | — | — | not started |
| Harness adapters | `harness/*` | — | — | not started |
| Orchestration, boards, routines, notify, mesh | many | — | — | not started |
