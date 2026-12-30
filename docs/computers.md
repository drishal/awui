# Linked computers

One awui linking another machine's over mutual TLS: after a one-code pairing,
the other computer's sessions show up in your own sidebar (with a computer
badge), open in the same chat view, and can run agents there. One connection
carries calls both ways, so a laptop behind NAT that only dials out is still
fully linked.

The web feature lives in **Settings → Computers**; the Rust server (`awui-serve`)
is the current native path for `/api/computers` and its link listener — the
TypeScript server in `src/server` is retained as the web fallback and has no
`/api/computers`, so its Settings panel says so honestly.

## What it is

Identity is a pinned Ed25519 key pair per machine
(`$XDG_STATE_HOME/awui/link/identity.json`, mode 0600, created on first use).
Links, grants, nicknames and revocations are **state**, never config:
`$XDG_STATE_HOME/awui/link/computers.json` (mode 0600), edited only through
Settings → Computers, `awui computer`, or `/api/computers` — never from a chat.
`config.yml`'s `link:` block is only this computer's reachability
(`enabled`, `name`, `reachable_on`, `port`; see
[configuration.md](configuration.md)).

Pairing works one way at a time:

- **Linking out (outbound)** — this computer mints a code and the other one
  redeems it, or the other computer's code is pasted here.
- **Being linked (inbound)** — another computer's owner mints a code, and this
  one's owner pastes it in Settings → Computers or `awui computer link <code>`.

The code is a 128-bit one-time secret the target's owner minted in an
authenticated session; holding it within its window (ten minutes by default,
30 s to 24 h by `--ttl`) is the approval, and five bad attempts or expiry burn
it. It carries the level and folders the target's owner chose — an **inbound**
decision about what the joiner may do here (presence, see sessions, run agents
in chosen folders, or full control with files and terminals). What this
computer may do on the other one, its **outbound** grant, is that owner's
decision in the same way: this side only learns it, and can hold itself to
less. Discovery (Tailscale, mDNS) names computers and shows
nearby candidates while the pairing sheet is open; it never grants trust. A key
change shows *Identity changed* until the pair is unlinked and linked again.

## Linking

Either machine starts:

1. **On the target** (the computer that will be linked to), mint a code:

   ```bash
   awui computer code --level run --folder ~/code --ttl 10m
   ```

   Levels are `none` (presence only), `see` (sessions), `run` (default:
   sessions and agents in the granted folders), and `full` (files, terminals,
   "ask me first" by default). `full` never maps to a harness's bypass mode.
   Each level is a fixed capability set the target enforces on every call.

2. **On the joiner**, redeem it — Settings → Computers → *Link a computer*, or:

   ```bash
   awui computer link awui-link:1:…
   ```

   Or pick a nearby computer shown while the pairing sheet is open (Tailscale
   or mDNS discovery; the words both screens compare are derived from the
   identities, never sent in the clear).

Either owner can change what they allow at any time (Settings → Computers, the
level and the folders under **Advanced**). The other computer picks the change
up at once while the two are connected, and on the next connection otherwise:
its menus, its chats there and its agents then offer exactly what is allowed.
**Most this computer may do there**, also under **Advanced**, holds this side
back: *Everything* uses all that computer allows, *Run agents* and *See
sessions* stop there even when it allows more. It never adds access, and work
already running there can still be stopped. To use nothing there, pause the
computer (`awui computer pause <name>` / `resume <name>` changes this side's links
without losing pins; `awui computer unlink <name>` forgets the link — the
other side learns when reachable).

## What runs on a linked computer

- **Sessions**: the target's own list, read-only merged into the sidebar; the
  target remains the source of every row. A chat opened there streams through
  the link; when the link is down the chat reads as read-only with an outage
  notice, and reconnects on its own.
- **Agents and delegation**: starting a chat there, continuing this chat's work
  on that computer (`POST /api/chats/:id/computers/:computer/continue` — a
  snapshot of the working tree is uploaded as a git bundle, the work lands in an
  isolated worktree of the target's copy, and the whole chat crosses with it: the
  target seeds it natively where its harness stores turns, or sends its numbered
  record, like a local handoff), and bringing the result back
  (`POST /api/chats/:id/bring-back`). A seed too big for one link frame folds its
  oldest turns into a one-line summary; the continued chat's agent then calls
  `handoff_read`, which asks the source computer for those turns over the link
  (`handoff.source`, authorized by the calling computer and the continuation id
  the source recorded when it sent the seed). Delegated rows on the target carry the
  computer's name.
- **Its agents**: `list_profiles` lists them under `computer:<name>`, and
  `delegate_task` with `computer` and a `role` alone starts that one: the target's
  own agent decides harness, model, access and isolation, and its grant to this
  computer is held against that. An unknown name is refused with the valid ones. A
  role named beside a `harness`, `model` or `thinkingLevel` is only a label, as it is
  locally. An agent limited to some projects is listed only when one of them is a
  granted folder. The agent's own caps (`maxConcurrent` and the like) and spend
  limits are not counted for linked tasks; the link's task limit is.
- **SSH**: the link itself is TLS, not SSH; nothing is tunneled over a shell.
  A computer reached only over SSH is not a linked computer — pair it instead
  if it runs awui.
- **Background jobs and runs**: a run started on the target keeps running
  there when the link drops (runs outlive clients); its rows catch up when the
  link returns. Files and terminals on the target need the `full` level, and a
  terminal there follows the same bounded-PTY rules as a local one.

## Security

Mutual TLS 1.3 whose certificate key is each side's pinned Ed25519 identity;
never `/api/*` and never loopback trust — a link caller is authenticated by its
pinned key, not by arriving from `127.0.0.1`. Nothing listens until a computer
is linked or a pairing window is open; the link port (default 4784) never
serves the web routes, and `AWUI_LINK=0` forces the feature off. Owner routes
need a full session: this machine, or a password sign-in — a limited invite
session can never link, unlink, or change a grant. An agent may not create
trust: grants change only from Settings → Computers, `awui computer`, or
`/api/computers`.

## Diagnosing

```bash
awui doctor                       # the setup, including the link listener's state
awui computer status              # this computer, its fingerprint, its linked list
awui computer list                # the linked rows: name, state, level, id
awui computer log <name> --tail 20  # the local audit: pairing, pin, revoke
curl -s http://127.0.0.1:4783/api/computers   # the owner route, from a signed-in session
```

The local audit is `$XDG_STATE_HOME/awui/link/audit.jsonl` (mode 0600), one
bounded JSON line per decision — pairing attempts, pins, revocations, calls
with byte counts — never prompts or credentials.

## Coming from the mesh

The retired `awui-mesh` feature (a `mesh:` block, peers over SSH/Docker/TLS,
the Peers panel, `awui peer`) is **not** this feature, and nothing imports it
automatically. An old `mesh:` block in `config.yml` is still parsed and kept
inert by the retained TypeScript server (it warns that the mesh is retired),
and old state under `$XDG_STATE_HOME/awui/mesh/` is left untouched; the Rust
server warns and ignores it. To move to linked computers, link the machines
again as above — pins, peers and invites from the mesh do not carry over.
