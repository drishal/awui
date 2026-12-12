# Rust migration status

Last updated 2026-12-12, on the `rust` branch. This picks up from the handoff plan (P1 to P4). Keep the TypeScript server under `src/server` as the reference until P4 says otherwise. Pi extensions, the legacy web UI and the Tern surface stay in TypeScript. The Rust server is the current native path for linked computers (`/api/computers`, `crates/awui-http/src/computers/`); the retained TypeScript web fallback has no `/api/computers` and keeps its retired mesh surface inert. The web Peers panel, its wording module, and their golden fixture were removed with the retired mesh; linked computers are documented in [computers.md](computers.md).

## Where things stand

| Phase | State |
| --- | --- |
| P1. Peer CLI | Done for every command the Rust mesh service can back. Commit `84e0466`. |
| P2. TLS in the real `MeshRuntime` | Not started. |
| P3. Detached tasks and remaining mesh services | Not started. |
| P4. Parity audit, then delete replaced TypeScript | Not started. |

## P1: what landed in 84e0466

- `awui peer` is back, as a port of `runPeerCli` (`src/server/mesh/cli.ts`) and `runServeStdio` (`serve.ts`) in `crates/awui-cli/src/peer.rs`. Exit codes match TypeScript: 0, 1, 2 (usage), 75 (`serve-stdio --attach` with no service), 78 (mesh off).
- Working commands: help, `status`, `list`, `log`, `remove`, `add`, `accept`, `test`, `cat`, `tasks`, `serve-stdio`, `bootstrap`.
- `serve-stdio` tries the running service's attach socket first, then serves in-process with its own task host and prints the same fallback note as TypeScript.
- The attach protocol moved from `awui-http/src/mesh_runtime.rs` to `awui-mesh/src/attach.rs` (the runtime re-exports it), because `awui-http` depends on `awui-cli`.
- `awui-mesh/src/manager.rs` connects to a peer over ssh, docker or TLS, with or without TOFU. It always kills and reaps the child, gives TypeScript's "has not accepted this machine yet" text, and appends the worker's stderr tail on `timeout` or `link_closed`.
- Only `PATH` is forwarded to a spawned link (`spawn::LINK_ENV`).
- `config::local_mesh_name` gives `mesh.name`, else the sanitized hostname, else `awui`. `AWUI_MESH=0` turns the mesh off for the CLI.
- Harness adapters are built by `awui_harness::registry::adapters`, shared by the server and in-process `serve-stdio`. `awui-serve` keeps its test-only `fake-awui` swap.

### Tests that pass at 84e0466

All run as `CARGO_TARGET_DIR=<lane dir> cargo +1.99.1 test ...`:

- `-p awui-serve --test peer`: 6 passed. These use the real binary with a fake `docker` on PATH, temp roots, `AWUI_HARNESSES=fake`, 127.0.0.1 and `PORT=0`. They passed 15 runs in a row.
- `-p awui-serve --test mesh_daemon`: 4 passed.
- `-p awui-mesh --lib`: 72 passed.
- `-p awui-cli --lib peer::`: 19 passed (ported from `tests/unit/mesh-cli.test.ts`).
- `-p awui-cli --test commands`: 4 passed.
- `-p awui-cli --test computers`: 3 passed. One assertion changed because it expected the old "awui peer is retired" text.
- `-p awui-http --test mesh_routes`: 12 passed.
- `-p awui-harness --lib registry`: 1 passed.

Known failures that are not from this work:

- `awui-cli --lib mcp_setup::tests::exit_codes_flags_and_json_shape` also fails on `0a45f35`, before P1. It expects `entries[1].kind` "one-time" and gets "automatic", and looks machine-dependent.
- `awui-mesh --test tls` binds `::1`, so it fails on machines without IPv6. It passes 9 of 9 with 127.0.0.1.

## Left in P1

1. Eight commands print `awui peer <cmd>: not available in this build yet` and exit 1, because the Rust service lacks what they need:
   - `ls` needs `fs.list` (and `fs.stat`).
   - `fetch` needs `handoff.*` and git bundle import.
   - `prune` needs the handoff-prune sweep.
   - `approvals`, `approve`, `deny`, `invite` need `local.approvals.*` and `local.invite.create` over the attach socket.
   - `join` needs `peer.redeem`.

   These skip TypeScript's usage checks for now (`ls lab` exits 1 here, 2 in TypeScript). Finish each one alongside its service in P3.
2. A decision is needed. TypeScript's `argvFor` launches `serve-stdio --peer X` without `--policy`, and its own `serve-stdio` refuses that with exit 2. So an ssh or docker peer only comes up when the far side has a forced command, such as the `authorized_keys` line `bootstrap` writes. Rust matches this exactly, and a test pins it. A plain docker peer works in neither version until this changes.
3. The running service still names itself `awui` by default, not the hostname, because `mesh_routes` tests assert `awui`. The CLI uses the hostname fallback, as TypeScript does. Align the daemon and update those tests.
4. TLS TOFU through `tls::into_stream_peer` is wired but has no end-to-end test.
5. `awui doctor` still warns that the mesh is retired, and `awui-serve`'s HELP does not list `peer`.
6. `commands.rs`'s `peer` arm builds its own tokio runtime. A caller already inside a runtime would panic. It's fine for the current callers.

## P2 to P4

These are unchanged from the handoff plan; nothing was started here.

- **P2.** Bind configured TLS addresses in the real `MeshRuntime`, store and renew certificate material privately and atomically in TypeScript's layout, reload cleanly, give every connection its own `MeshService`, and dial TLS peers from the CLI connector. Read `src/server/mesh/daemon.ts`, `tls.ts`, `cert.ts`, `transport.ts`.
- **P3.** Rust `MeshService` serves only `peer.hello/auth/ping/info`, `fs.read` and `task.open/prompt/list/attach`. TypeScript also serves `fs.list`, `fs.stat`, `fs.write`, `handoff.abort/begin/chunk/export/finish/read`, `local.approvals.decide/list`, `local.invite.create`, `peer.redeem`, `task.abort/answer/close/config/history` and `term.attach/close/input/list/open/resize`. Add detached tasks with TTL, then finish the eight deferred CLI commands.
- **P4.** Audit the remaining TypeScript server against Rust, then delete only what has a proven replacement.

## Environment used for this slice

This ran in a cloud container, not in `devenv`. It used rustup toolchain 1.99.1 (the `devenv.nix` pin), `CARGO_TARGET_DIR=/home/claude/.cache/awui-target` and `CARGO_INCREMENTAL=0`. There was no live service on 4783, no live models and no credentials. The untracked P1 drafts from the old machine weren't available, so P1 was rebuilt from the TypeScript source.
