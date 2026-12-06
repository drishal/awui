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
| Guests | `guests.ts` | — | — | not started |
| Idempotency | `idempotency.ts` | — | — | not started |
| SSE (overview, rooms, chat, terminal) | `app.ts` | — | — | not started |
| Sessions, catalog, search, files, git | many | — | — | not started |
| Chat engine | `chats/chat.ts` | — | — | not started |
| Harness adapters | `harness/*` | — | — | not started |
| Orchestration, boards, routines, notify, mesh | many | — | — | not started |
