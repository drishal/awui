//! `awui peer …`, the person-facing half of the legacy awui-mesh/1 service, ported from
//! src/server/mesh/cli.ts (the golden: its wording, exit codes and order of checks). Every
//! pairing decision a human makes runs through here: the pin a first contact is confirmed into
//! (`add`, asked by default), the accept a pending request waits for (`accept`, with its policy),
//! the check that a link works (`test`), and the revocation (`remove`). The only key printed is
//! the public one. `serve-stdio` is the worker end of a link: it attaches to a running service's
//! socket first and otherwise serves the link in-process, protocol on stdout and logs on stderr.
//! The commands whose wire methods the Rust service does not serve yet say so plainly (exit 1).

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use awui_core::config::{Env, ServerConfig, config_dir, load_config};
use awui_core::user_config::read_user_config;
use awui_mesh::spawn::{check_ssh_dest, shell_quote, ssh_remote_argv};
use awui_harness::types::Adapter;
use awui_mesh::config::{MeshFileConfig, MeshSettings, local_mesh_name, parse_mesh};
use awui_mesh::identity::{Identity, sas_of};
use awui_mesh::manager::{Connector, PeerConnection};
use awui_mesh::serve::ForcedPeer;
use awui_mesh::store::{PeerEntry, PeerStore, PinBook, merge_peers, pending_node_id, public_key_bytes, public_key_of};
use serde_json::{Value, json};

/// OK; the command did what was asked.
pub const EXIT_OK: u8 = 0;
/// A real failure (a refused pin, a link that would not come up).
pub const EXIT_FAILED: u8 = 1;
/// The command line itself was wrong.
pub const EXIT_USAGE: u8 = 2;
/// serve-stdio --attach found no running service (EX_TEMPFAIL): a later try may work.
pub const EXIT_TEMPFAIL: u8 = 75;
/// The mesh is off, or config.yml is broken (EX_CONFIG): retrying cannot help.
pub const EXIT_CONFIG: u8 = 78;

const MESH_OFF_HINT: &str = "the mesh is off on this node; set mesh.enabled: true in awui's config.yml";
/// A peer name as config.yml spells it, written the way TypeScript prints its regex.
const NAME_PATTERN: &str = "/^[A-Za-z0-9._-]{1,64}$/";

/// The commands this build parses but cannot serve: each needs a wire method (fs.list,
/// handoff.*, local.approvals.*, local.invite.create, peer.redeem) or a local sweep
/// (handoff worktrees) the Rust mesh does not have yet. Said plainly, never faked.
pub const NOT_PORTED: [&str; 8] = ["ls", "fetch", "prune", "approvals", "approve", "deny", "invite", "join"];


/// The usage text, word for word as TypeScript's PEER_USAGE.
pub const PEER_USAGE: &str = r#"awui peer — the mesh's peer commands

Usage:
  awui peer status                          The mesh here: on/off, this node's id and public key, pins
  awui peer add <name> [--yes]              First contact with a configured peer: pin its key (asked)
  awui peer accept <name> --policy <p> [--yes]   On the target: pin a pending caller under a policy
  awui peer list                            The configured peers and what is pinned about them
  awui peer test <name>                     Handshake and peer.info, without opening a task
  awui peer remove <name>                   Forget a peer: drop its outbound, inbound and pending pins
  awui peer prune [--dry-run]               Prune finished handoff worktrees: clean, expired ones only
  awui peer log [--peer <name>] [--tail N]  The audit log of decisions this node made
  awui peer ls <name> <path>                A folder on a peer: names, types, sizes
  awui peer cat <name> <path>               A file on a peer, raw to stdout (at most 4 MiB)
  awui peer tasks <name>                    The peer's live tasks (its awui service runs them)
  awui peer approvals                       What this node's service is waiting for you to answer
  awui peer approve <id> [--for-link]      Answer one: allow once, or for this link's lifetime
  awui peer deny <id>                       Answer one: no
  awui peer fetch <name> <remoteTaskId|worktree>   Bring a peer's handed-off work back as a local ref
  awui peer invite [--policy <p>] [--ttl 10m] [--address host:port]   A single-use pairing code
  awui peer join <code> [--name <n>]        Pin the key an invite code carries, redeem it over TLS, save the peer
  awui peer serve-stdio [--peer <name>] [--policy <p>] [--ephemeral] [--attach]   The worker end of a link (SSH/docker)
  awui peer bootstrap <ssh-dest> [--policy <p>] [--root <path>] [--repo <url>] [--pubkey <path>] [--run]
                                            Print the setup commands a worker needs (with --run: run them
                                            over ssh after showing and asking)

add and accept are the two halves of one pairing: add pins the other machine's
key here (TOFU, confirmed by comparing node ids and the six-digit SAS), accept
pins this machine's key there. invite and join are the same pairing when the
two machines cannot be side by side: invite prints a single-use code carrying
this node's key, join pins the key the code carries, redeems the invite over TLS,
and leaves a request the target's owner still accepts. approvals, approve, deny,
and invite talk to this node's own running awui service (its attach socket).
Policy names come from mesh.policies or the built-ins (none, worker, peer).

Exit codes: 0 ok, 1 failed, 2 usage, 78 the mesh is off or config.yml is broken."#;


/// What the CLI reads and writes; a test hands in its own collectors instead of the process's.
pub struct PeerIo<'a> {
    pub env: &'a Env,
    pub out: &'a mut dyn Write,
    pub err: &'a mut dyn Write,
    /// One question, answered with the typed line; absent when there is no terminal to ask on.
    pub ask: Option<&'a mut dyn FnMut(&str) -> String>,
    /// How one `bootstrap --run` step is executed (an ssh argv, no shell); the real ssh by default.
    pub run_step: Option<&'a mut dyn FnMut(&[String]) -> i32>,
}
impl PeerIo<'_> {
    fn out(&mut self, line: &str) { let _ = writeln!(self.out, "{line}"); }
    fn err(&mut self, line: &str) { let _ = writeln!(self.err, "{line}"); }
}

/// What one run reads once: config.yml's mesh block, the server config, whether the mesh is on.
struct Read { mesh: Option<MeshFileConfig>, config: ServerConfig, on: bool }
impl Read {
    fn state_dir(&self) -> &Path { &self.config.state_dir }
    fn pins(&self) -> PinBook { PinBook::new(self.state_dir().join("mesh").join("pins.json")) }
    fn peers_file(&self) -> PathBuf { self.state_dir().join("mesh").join("peers.json") }
    fn local_name(&self) -> String { local_mesh_name(self.mesh.as_ref().and_then(|mesh| mesh.name.as_deref())) }
    fn configured(&self) -> &[PeerEntry] { self.mesh.as_ref().map_or(&[], |mesh| mesh.peers.as_slice()) }
}

/// TypeScript's `meshEnabled`: `AWUI_MESH=0` forces it off, else only `mesh.enabled: true` is on.
fn mesh_enabled(mesh: Option<&MeshFileConfig>, env: &Env) -> bool { env.get("AWUI_MESH") != Some("0") && mesh.is_some_and(|mesh| mesh.enabled == Some(true)) }

/// Config and the mesh block as this process reads them, once: a CLI run is one shot.
fn settings(env: &Env) -> Result<Read, String> {
    let raw = read_user_config(config_dir(env).as_deref()).map_err(|error| error.to_string())?;
    let mesh = match &raw {
        Some(read) => parse_mesh(read.config.mesh.as_ref().unwrap_or(&serde_norway::Value::Null)).map_err(|error| format!("{}: mesh: {error}", read.file.display()))?,
        None => None,
    };
    let config = load_config(env, raw.as_ref().map(|read| &read.config)).map_err(|error| error.to_string())?;
    let on = mesh_enabled(mesh.as_ref(), env);
    Ok(Read { mesh, config, on })
}

/// The flags one command takes, as parsed strictly.
#[derive(Debug, Default)]
struct Flags { yes: bool, policy: Option<String>, peer: Option<String>, tail: Option<usize>, run: bool, dry_run: bool, root: Option<String>, repo: Option<String>, pubkey: Option<String> }

/// One command line, parsed strictly: its positional words and its flags, in any order, with
/// nothing else. A flag a command does not take is a usage error, never an ignored word.
fn parse_line(args: &[String], value_flags: &[&str], bare_flags: &[&str]) -> Result<(Vec<String>, Flags), String> {
    let mut words = Vec::new();
    let mut flags = Flags::default();
    let mut at = 0;
    while at < args.len() {
        let arg = args[at].as_str();
        at += 1;
        if bare_flags.contains(&arg) {
            match arg { "--run" => flags.run = true, "--dry-run" => flags.dry_run = true, _ => flags.yes = true }
            continue;
        }
        // TypeScript accepts approve's --for-link on every line; only the commands that use it read it.
        if arg == "--for-link" { continue; }
        if !value_flags.contains(&arg) {
            if arg.starts_with("--") { return Err(format!("unknown option: {arg}")); }
            words.push(arg.to_string());
            continue;
        }
        let Some(value) = args.get(at) else { return Err(format!("{arg} needs a value")) };
        at += 1;
        match arg {
            "--policy" => flags.policy = Some(value.clone()),
            "--peer" => flags.peer = Some(value.clone()),
            "--root" => flags.root = Some(value.clone()),
            "--repo" => flags.repo = Some(value.clone()),
            "--pubkey" => flags.pubkey = Some(value.clone()),
            _ => match value.parse::<usize>() {
                Ok(n) if n > 0 => flags.tail = Some(n),
                _ => return Err(format!("{arg} takes a positive number")),
            },
        }
    }
    Ok((words, flags))
}
const YES: [&str; 2] = ["--yes", "-y"];

/// TypeScript's NAME_RE, the same test the attach prologue holds a forced peer to.
fn valid_name(name: &str) -> bool { !name.is_empty() && name.len() <= 64 && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-')) }

/// One positional word that must be a peer name, or the error to print.
fn peer_name(words: &[String], command: &str) -> Result<String, String> {
    let Some(word) = words.first() else { return Err(format!("{command} needs a peer name")) };
    if let Some(extra) = words.get(1) { return Err(format!("unexpected word {extra}")); }
    if !valid_name(word) { return Err(format!("peer name {} must match {NAME_PATTERN}", serde_json::to_string(word).unwrap_or_default())); }
    Ok(word.clone())
}

/// Whether a `y/N` question is answered yes; no terminal and no --yes means no.
fn confirmed(io: &mut PeerIo<'_>, yes: bool, question: &str) -> bool {
    if yes { return true; }
    let Some(ask) = io.ask.as_mut() else {
        io.err("awui: this command asks before it pins, and there is no terminal to ask on; pass --yes for scripts");
        return false;
    };
    let answer = ask(question);
    matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes")
}

fn now_ms() -> i64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |duration| duration.as_millis() as i64) }

/// `awui peer …` with the process's own streams: a terminal (when stdin is one) answers questions,
/// and `serve-stdio` speaks its protocol on the real stdout.
pub fn run_from_process(args: &[String], env: &Env) -> u8 {
    use std::io::IsTerminal;
    let mut out = std::io::stdout();
    let mut err = std::io::stderr();
    let mut terminal = |question: &str| {
        // The question goes where the answer is typed, as TypeScript's readline asks it.
        let mut stdout = std::io::stdout();
        let _ = write!(stdout, "{question}");
        let _ = stdout.flush();
        let mut line = String::new();
        let _ = std::io::stdin().read_line(&mut line);
        line
    };
    let ask: Option<&mut dyn FnMut(&str) -> String> = if std::io::stdin().is_terminal() { Some(&mut terminal) } else { None };
    let mut io = PeerIo { env, out: &mut out, err: &mut err, ask, run_step: None };
    run(args, &mut io)
}

/// `awui peer …`: the exit code, after printing what the command found. Reading commands
/// (status, list, log, remove) work with the mesh off and say so; the commands that open a
/// link or write a pin refuse with 78 instead.
pub fn run(args: &[String], io: &mut PeerIo<'_>) -> u8 {
    // Usage needs no runtime, and a caller already inside one (a test's) may ask for it.
    match args.first().map(String::as_str) {
        None => { io.err(PEER_USAGE); let _ = io.err.flush(); return EXIT_USAGE; }
        Some("--help" | "-h" | "help") => { io.out(PEER_USAGE); let _ = io.out.flush(); return EXIT_OK; }
        Some(_) => {}
    }
    let runtime = match tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build() {
        Ok(runtime) => runtime,
        Err(error) => { io.err(&format!("awui peer: {error}")); return EXIT_FAILED; }
    };
    let code = match runtime.block_on(dispatch(args, io)) {
        Ok(code) => code,
        Err(message) => { io.err(&format!("awui peer: {message}")); EXIT_FAILED }
    };
    let _ = io.out.flush();
    let _ = io.err.flush();
    // serve-stdio may leave a blocking stdin read behind; waiting for it would hang the exit.
    runtime.shutdown_background();
    code
}

async fn dispatch(args: &[String], io: &mut PeerIo<'_>) -> Result<u8, String> {
    let Some(command) = args.first().map(String::as_str) else { io.err(PEER_USAGE); return Ok(EXIT_USAGE) };
    if matches!(command, "--help" | "-h" | "help") { io.out(PEER_USAGE); return Ok(EXIT_OK); }
    let rest = &args[1..];
    let fail = |io: &mut PeerIo<'_>, message: &str, code: u8| { io.err(&format!("awui peer {command}: {message}")); code };
    // A usage error carries the usage: the line was wrong, so show how to write it.
    let fail_usage = |io: &mut PeerIo<'_>, message: &str| { io.err(&format!("awui peer {command}: {message}\n\n{PEER_USAGE}")); EXIT_USAGE };
    match command {
        "status" | "list" => {
            let (words, _) = match parse_line(rest, &[], &YES) { Ok(parsed) => parsed, Err(error) => return Ok(fail_usage(io, &error)) };
            if let Some(word) = words.first() { return Ok(fail_usage(io, &format!("unexpected word {word}"))); }
            let read = match settings(io.env) { Ok(read) => read, Err(error) => return Ok(fail(io, &error, EXIT_CONFIG)) };
            if command == "status" { Ok(status_command(io, &read)) } else { list_command(io, &read) }
        }
        "log" => {
            let (words, flags) = match parse_line(rest, &["--peer", "--tail"], &YES) { Ok(parsed) => parsed, Err(error) => return Ok(fail_usage(io, &error)) };
            let read = match settings(io.env) { Ok(read) => read, Err(error) => return Ok(fail(io, &error, EXIT_CONFIG)) };
            Ok(log_command(io, &read, &words, &flags))
        }
        "remove" => {
            let (words, _) = match parse_line(rest, &[], &YES) { Ok(parsed) => parsed, Err(error) => return Ok(fail_usage(io, &error)) };
            let name = match peer_name(&words, command) { Ok(name) => name, Err(error) => return Ok(fail_usage(io, &error)) };
            let read = match settings(io.env) { Ok(read) => read, Err(error) => return Ok(fail(io, &error, EXIT_CONFIG)) };
            remove_command(io, &read, &name)
        }
        "cat" => {
            // Peer name and path, exactly two words: the path is the peer's own to interpret.
            let (words, _) = match parse_line(rest, &[], &YES) { Ok(parsed) => parsed, Err(error) => return Ok(fail_usage(io, &error)) };
            if words.len() < 2 { return Ok(fail_usage(io, &format!("{command} needs a peer name and a path on that peer"))); }
            if let Some(extra) = words.get(2) { return Ok(fail_usage(io, &format!("unexpected word {extra}"))); }
            let read = match settings(io.env) { Ok(read) => read, Err(error) => return Ok(fail(io, &error, EXIT_CONFIG)) };
            if !read.on { return Ok(fail(io, MESH_OFF_HINT, EXIT_CONFIG)); }
            Ok(cat_command(io, &read, &words[0], &words[1]).await)
        }
        "tasks" => {
            let (words, _) = match parse_line(rest, &[], &YES) { Ok(parsed) => parsed, Err(error) => return Ok(fail_usage(io, &error)) };
            let name = match peer_name(&words, command) { Ok(name) => name, Err(error) => return Ok(fail_usage(io, &error)) };
            let read = match settings(io.env) { Ok(read) => read, Err(error) => return Ok(fail(io, &error, EXIT_CONFIG)) };
            if !read.on { return Ok(fail(io, MESH_OFF_HINT, EXIT_CONFIG)); }
            Ok(tasks_command(io, &read, &name).await)
        }
        "serve-stdio" => Ok(serve_stdio(rest, io).await),
        "add" | "accept" | "test" => {
            // The command line is judged first (usage is usage whatever the config says).
            let value_flags: &[&str] = if command == "accept" { &["--policy"] } else { &[] };
            let (words, flags) = match parse_line(rest, value_flags, &YES) { Ok(parsed) => parsed, Err(error) => return Ok(fail_usage(io, &error)) };
            let name = match peer_name(&words, command) { Ok(name) => name, Err(error) => return Ok(fail_usage(io, &error)) };
            let read = match settings(io.env) { Ok(read) => read, Err(error) => return Ok(fail(io, &error, EXIT_CONFIG)) };
            if !read.on { return Ok(fail(io, MESH_OFF_HINT, EXIT_CONFIG)); }
            match command {
                "accept" => accept_command(io, &read, &name, &flags),
                "add" => add_command(io, &read, &name, &flags).await,
                _ => Ok(test_command(io, &read, &name).await),
            }
        }
        "bootstrap" => bootstrap_command(io, rest),
        other if NOT_PORTED.contains(&other) => {
            // An honest gap: the TypeScript server serves these, this build does not yet.
            io.err(&format!("awui peer {other}: not available in this build yet"));
            Ok(EXIT_FAILED)
        }
        other => { io.err(&format!("awui peer: unknown command {other}\n\n{PEER_USAGE}")); Ok(EXIT_USAGE) }
    }
}

/// A usage refusal raised inside a command body.
fn fail_parse(io: &mut PeerIo<'_>, message: &str) -> u8 { io.err(&format!("awui: {message}\n\n{PEER_USAGE}")); EXIT_USAGE }

/// "mesh: off" and the one-line hint, for the reading commands that still answer when off.
fn say_off(io: &mut PeerIo<'_>) -> u8 { io.out("mesh: off"); io.out(&format!("  {MESH_OFF_HINT}")); EXIT_OK }

/// config.yml's peers plus the saved ones, config winning on a name clash. A broken peers.json
/// is left to the connect's own error; a listing still names the config's peers.
fn configured_peers(read: &Read) -> Vec<PeerEntry> {
    let saved = PeerStore::new(read.peers_file()).read().unwrap_or_default();
    merge_peers(read.configured(), &saved)
}
fn kind_of(peer: &PeerEntry) -> &'static str { if peer.ssh.is_some() { "ssh" } else if peer.docker.is_some() { "docker" } else { "tls" } }
fn transport_of(peer: &PeerEntry) -> String {
    match (&peer.ssh, &peer.docker) { (Some(ssh), _) => format!("ssh {ssh}"), (None, Some(docker)) => format!("docker {docker}"), _ => format!("tls {}", peer.tls.as_deref().unwrap_or("")) }
}
/// TypeScript's snapshot lists each kind sorted by name.
fn by_name<T>(items: impl Iterator<Item = (String, T)>) -> Vec<(String, T)> { let mut items: Vec<_> = items.collect(); items.sort_by(|a, b| a.0.cmp(&b.0)); items }

/// The mesh's own state here, honest about off: nothing is created on disk just to look.
fn status_command(io: &mut PeerIo<'_>, read: &Read) -> u8 {
    if !read.on { return say_off(io); }
    let identity = match Identity::load_or_create(read.state_dir()) { Ok(identity) => identity, Err(error) => { io.err(&format!("awui peer status: {error}")); return EXIT_FAILED; } };
    let snapshot = read.pins().snapshot().ok();
    io.out("mesh: on");
    io.out(&format!("name: {}", read.local_name()));
    io.out(&format!("node id: {}", identity.node_id()));
    // The one key on stdout, on purpose: it is the value a person pastes into the other side's
    // accept. The private key never leaves the state folder.
    io.out(&format!("public key: {}", public_key_of(identity.public_key())));
    let peers = configured_peers(read);
    io.out(&format!("configured peers: {}", if peers.is_empty() { "none".into() } else { peers.iter().map(|peer| format!("{} ({})", peer.name, kind_of(peer))).collect::<Vec<_>>().join(", ") }));
    if let Some(snapshot) = snapshot {
        let none_or = |items: Vec<String>| if items.is_empty() { "none".to_string() } else { items.join(", ") };
        io.out(&format!("outbound pins: {}", none_or(by_name(snapshot.outbound.keys().map(|name| (name.clone(), ()))).into_iter().map(|(name, ())| name).collect())));
        io.out(&format!("inbound pins: {}", none_or(by_name(snapshot.inbound.values().map(|pin| (pin.name.clone(), pin.policy.clone()))).into_iter().map(|(name, policy)| format!("{name} (policy {policy})")).collect())));
        io.out(&format!("pending requests: {}", none_or(by_name(snapshot.pending.values().map(|pin| (pin.name.clone(), ()))).into_iter().map(|(name, ())| name).collect())));
    }
    EXIT_OK
}

/// The configured inventory with what is pinned about each, without opening a link.
fn list_command(io: &mut PeerIo<'_>, read: &Read) -> Result<u8, String> {
    if !read.on { return Ok(say_off(io)); }
    let snapshot = read.pins().snapshot()?;
    let peers = configured_peers(read);
    if peers.is_empty() { io.out("No mesh peers are configured (mesh.peers in config.yml, or the Settings dialog)."); }
    for peer in &peers {
        io.out(&format!("{}  {}  {}", peer.name, transport_of(peer), if snapshot.outbound.contains_key(&peer.name) { "pinned" } else { "not pinned" }));
    }
    if !snapshot.pending.is_empty() {
        let pending = by_name(snapshot.pending.values().map(|pin| (pin.name.clone(), ()))).into_iter().map(|(name, ())| format!("{name} (accept with --policy <p>)")).collect::<Vec<_>>();
        io.out(&format!("pending requests: {}", pending.join(", ")));
    }
    Ok(EXIT_OK)
}

/// The audit log's tail: who asked for what, and what this node answered.
fn log_command(io: &mut PeerIo<'_>, read: &Read, words: &[String], flags: &Flags) -> u8 {
    if let Some(word) = words.first() { return fail_parse(io, &format!("unexpected word {word}")); }
    if !read.on { return say_off(io); }
    let audit = awui_mesh::audit::AuditLog::new(Some(read.state_dir().join("mesh").join("audit.jsonl")));
    let entries = audit.tail(flags.tail.unwrap_or(20));
    let shown: Vec<_> = entries.into_iter().filter(|entry| flags.peer.is_none() || entry.peer == flags.peer).collect();
    if shown.is_empty() {
        match &flags.peer { None => io.out("The audit log has no entries yet."), Some(peer) => io.out(&format!("The audit log has no entries for peer \"{peer}\".")) }
        return EXIT_OK;
    }
    for entry in shown {
        let at = awui_harness::session_files::iso_time(entry.ts);
        let fields = [at, entry.peer.unwrap_or_else(|| "-".into()), entry.method, entry.decision, entry.target.unwrap_or_default(), entry.outcome.unwrap_or_default()];
        io.out(&fields.into_iter().filter(|value| !value.is_empty()).collect::<Vec<_>>().join("  "));
    }
    EXIT_OK
}

/// Revocation is local state, so it works with the mesh off too. The saved entry goes with the
/// pins: a peer joined from an invite lives in peers.json, and dropping only the pins would
/// leave it "configured" here.
fn remove_command(io: &mut PeerIo<'_>, read: &Read, name: &str) -> Result<u8, String> {
    let saved = PeerStore::new(read.peers_file());
    let mut saved_removed = false;
    let mut saved_error = None;
    match saved.read() {
        Ok(peers) => {
            saved_removed = peers.iter().any(|peer| peer.name.eq_ignore_ascii_case(name));
            if saved_removed && let Err(error) = saved.remove(name) { saved_error = Some(error); }
        }
        Err(error) => saved_error = Some(error),
    }
    read.pins().remove_by_name(name)?;
    if let Some(error) = saved_error {
        io.err(&format!("awui peer remove: {error}; its pins are dropped, but the saved entry could not be read or written. Fix {} and rerun.", read.peers_file().display()));
        return Ok(EXIT_FAILED);
    }
    io.out(&format!("Forgot {name}: its outbound, inbound and pending pins are dropped here{}. It takes effect on the peer's next call.", if saved_removed { ", and its saved peer entry is gone" } else { "" }));
    if read.configured().iter().any(|peer| peer.name.eq_ignore_ascii_case(name)) {
        io.out(&format!("  {name} is still listed under mesh.peers in config.yml: that file is yours, so edit it to stop reaching that machine."));
    }
    Ok(EXIT_OK)
}

/// A connector over this run's own config, identity, pins, and saved peers.
fn connector(read: &Read, env: &Env) -> Connector {
    Connector {
        state_dir: read.state_dir().to_path_buf(),
        local_name: read.local_name(),
        pins: read.pins(),
        configured: read.configured().to_vec(),
        // Peers a join saved are as reachable as config's own; a broken file is the connect's error.
        saved: PeerStore::new(read.peers_file()).read().unwrap_or_default(),
        path: env.get(awui_mesh::spawn::LINK_ENV[0]).map(std::ffi::OsString::from),
    }
}

/// One failed call to a peer: its own words for why, at the CLI's failure code.
fn peer_failure(io: &mut PeerIo<'_>, command: &str, name: &str, message: &str) -> u8 { io.err(&format!("awui peer {command}: {name}: {message}")); EXIT_FAILED }

/// How much `cat` will carry: the wire's own bound for one read, and the file cap.
const CAT_CHUNK_BYTES: usize = 512 * 1024;
const CAT_MAX_BYTES: usize = 4 * 1024 * 1024;

/// `awui peer cat <name> <path>`: the file's bytes, exactly, to stdout, read in bounded chunks up
/// to the 4 MiB cap, so a peer file larger than that is a refusal, not a truncation.
async fn cat_command(io: &mut PeerIo<'_>, read: &Read, name: &str, target: &str) -> u8 {
    let connection = match connector(read, io.env).connect(name, false).await { Ok(connection) => connection, Err(error) => return peer_failure(io, "cat", name, &error.message) };
    let mut file = Vec::new();
    let result = async {
        loop {
            let answer = connection.request("fs.read", json!({ "path": target, "offset": file.len(), "length": CAT_CHUNK_BYTES })).await.map_err(|error| error.message().to_string())?;
            let Some(data) = answer.get("data").and_then(Value::as_str) else { return Err(format!("the peer \"{name}\" answered fs.read without data")) };
            use base64::Engine as _;
            file.extend(base64::engine::general_purpose::STANDARD.decode(data).map_err(|error| error.to_string())?);
            if answer.get("eof") == Some(&Value::Bool(true)) { return Ok(()); }
            if file.len() >= CAT_MAX_BYTES { return Err(format!("the file is larger than {CAT_MAX_BYTES} bytes")); }
        }
    }.await;
    connection.close().await;
    if let Err(message) = result { return peer_failure(io, "cat", name, &message); }
    let _ = io.out.write_all(&file);
    EXIT_OK
}

/// `awui peer tasks <name>`: what that peer's awui service is running for this machine.
async fn tasks_command(io: &mut PeerIo<'_>, read: &Read, name: &str) -> u8 {
    let connection = match connector(read, io.env).connect(name, false).await { Ok(connection) => connection, Err(error) => return peer_failure(io, "tasks", name, &error.message) };
    let rows = connection.request("task.list", json!({})).await;
    connection.close().await;
    let rows = match rows { Ok(rows) => rows, Err(error) => return peer_failure(io, "tasks", name, error.message()) };
    // The worker's own words for state and cwd; a row without the fields a listing shows is dropped, not guessed at.
    let rows: Vec<&Value> = rows.as_array().map(|rows| rows.iter().filter(|row| {
        row.get("remoteTaskId").and_then(Value::as_str).is_some_and(|id| !id.is_empty())
            && ["harness", "cwd", "state"].iter().all(|key| row.get(*key).is_some_and(Value::is_string))
            && ["lastSeq", "createdAt"].iter().all(|key| row.get(*key).is_some_and(Value::is_number))
    }).collect()).unwrap_or_default();
    if rows.is_empty() { io.out(&format!("No tasks are live on {name}.")); return EXIT_OK; }
    for row in rows {
        let text = |key: &str| js_string(&row[key]);
        io.out(&format!("{}  {}  {}  {}  (event {})", text("remoteTaskId"), text("harness"), text("state"), text("cwd"), text("lastSeq")));
    }
    EXIT_OK
}

/// JavaScript's `String(value)` for the JSON shapes a peer answers with.
fn js_string(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Null => "null".into(),
        Value::Array(items) => items.iter().map(|item| if item.is_null() { String::new() } else { js_string(item) }).collect::<Vec<_>>().join(","),
        Value::Object(_) => "[object Object]".into(),
        other => other.to_string(),
    }
}

/// `awui peer add <name>`: the leader's first contact. The peer must already be in config.yml
/// (this command never edits it); the link comes up in TOFU mode, and the key it presents is
/// pinned only after the person has compared the node id and SAS. A pin held under a different
/// key is never silently replaced.
async fn add_command(io: &mut PeerIo<'_>, read: &Read, name: &str, flags: &Flags) -> Result<u8, String> {
    if !read.configured().iter().any(|peer| peer.name.eq_ignore_ascii_case(name)) {
        io.err(&format!("awui peer add: no mesh peer called \"{name}\" is configured. Add to config.yml first:"));
        io.err("");
        io.err("mesh:");
        io.err("  peers:");
        io.err(&format!("    - name: {name}"));
        io.err("      ssh: user@host        # or docker: container");
        return Ok(EXIT_FAILED);
    }
    let connector = connector(read, io.env);
    let connection = match connector.connect(name, true).await {
        Ok(connection) => connection,
        Err(error) if error.code.as_deref() == Some("pin_mismatch") => {
            io.err(&format!("awui peer add: {} Run `awui peer remove {name}` first if you mean to re-pin it.", error.message));
            return Ok(EXIT_FAILED);
        }
        Err(error) => { io.err(&format!("awui peer add: {}", error.message)); return Ok(EXIT_FAILED); }
    };
    let code = add_confirm(io, read, name, flags, &connection);
    connection.close().await;
    code
}

fn add_confirm(io: &mut PeerIo<'_>, read: &Read, name: &str, flags: &Flags, connection: &PeerConnection) -> Result<u8, String> {
    let node_id = awui_mesh::identity::node_id_of(&connection.outcome.server_key);
    io.out(&format!("peer: {}", connection.name));
    io.out(&format!("node id: {node_id}"));
    io.out(&format!("SAS: {}", connection.outcome.sas));
    if !confirmed(io, flags.yes, "Pin this key? [y/N] ") {
        io.err("awui peer add: not pinned; the peer stays unpinned here");
        return Ok(EXIT_FAILED);
    }
    read.pins().set_outbound(name, connection.outcome.server_key, now_ms())?;
    io.out(&format!("Pinned {name} ({node_id})."));
    if !connection.outcome.paired {
        // The worker has not accepted this machine yet; that half runs over there.
        io.out(&format!("On the target, run: awui peer accept {} --policy worker", read.local_name()));
    }
    Ok(EXIT_OK)
}

/// Policy names in TypeScript's order: the built-ins first, then config's own.
fn policy_names(policies: &std::collections::BTreeMap<String, awui_mesh::policy::Policy>) -> Vec<String> {
    let builtins = ["none", "worker", "peer"];
    builtins.iter().map(|name| (*name).to_string()).chain(policies.keys().filter(|name| !builtins.contains(&name.as_str())).cloned()).collect()
}

/// `awui peer accept <name> --policy <p>`: the target's half. The pending request the caller
/// left on its first hello is pinned inbound under the named policy, which must exist, because
/// a typo would otherwise pin a floor silently.
fn accept_command(io: &mut PeerIo<'_>, read: &Read, name: &str, flags: &Flags) -> Result<u8, String> {
    let raw = read.mesh.as_ref().map(|mesh| mesh.policies.clone()).unwrap_or_default();
    let policies = match awui_mesh::policy::resolve_policies(&raw) { Ok(policies) => policies, Err(error) => { io.err(&format!("awui peer accept: {error}")); return Ok(EXIT_CONFIG); } };
    // An explicitly named policy is judged before anything is read: a typo is a typo whether
    // or not the caller has a pending entry yet.
    if let Some(policy) = &flags.policy && !policies.contains_key(policy) {
        io.err(&format!("awui peer accept: no mesh policy named \"{policy}\" (have: {})", policy_names(&policies).join(", ")));
        return Ok(EXIT_CONFIG);
    }
    // The name in a pending request is whatever the caller claimed, so two callers can claim
    // the same one; never guess which key the person meant.
    let snapshot = read.pins().snapshot()?;
    let same_name: Vec<_> = snapshot.pending.values().filter(|entry| entry.name == name).collect();
    if same_name.len() > 1 {
        let ids = same_name.iter().map(|entry| pending_node_id(entry)).collect::<Result<Vec<_>, _>>()?;
        io.err(&format!("awui peer accept: {} pending requests claim the name \"{name}\" ({}); `awui peer remove {name}` and have the right node contact this one again", same_name.len(), ids.join(", ")));
        return Ok(EXIT_FAILED);
    }
    let Some(pending) = same_name.first() else {
        io.err(&format!("awui peer accept: no pending request from \"{name}\". It appears after that node first contacts this one (its leader runs `awui peer add {name}`), or after it redeems an invite."));
        return Ok(EXIT_FAILED);
    };
    // An invited request carries the policy its invite named, so --policy is optional there and
    // pre-filled; a plain first contact still needs it spelled out.
    let Some(policy) = flags.policy.clone().or_else(|| pending.invited.as_ref().map(|invited| invited.policy.clone())) else {
        return Ok(fail_parse(io, "--policy is needed (built-ins: none, worker, peer; or a mesh.policies name; an invited request pre-fills its own)"));
    };
    if !policies.contains_key(&policy) {
        // Only the invited policy reaches this unchecked: pinning a name that resolves to "none"
        // would silently hold a caller to the floor.
        io.err(&format!("awui peer accept: the invite's policy \"{policy}\" is not configured here (have: {})", policy_names(&policies).join(", ")));
        return Ok(EXIT_CONFIG);
    }
    let identity = match Identity::load_or_create(read.state_dir()) { Ok(identity) => identity, Err(error) => { io.err(&format!("awui peer accept: {error}")); return Ok(EXIT_FAILED); } };
    let key = public_key_bytes(&pending.public_key)?;
    io.out(&format!("name: {}", pending.name));
    io.out(&format!("node id: {}", awui_mesh::identity::node_id_of(&key)));
    io.out(&format!("SAS: {}", sas_of(&key, identity.public_key(), awui_mesh::handshake::SAS_CONTEXT)));
    io.out(&format!("policy: {policy}{}", if flags.policy.is_none() { " (pre-filled from the invite)" } else { "" }));
    if !confirmed(io, flags.yes, &format!("Accept and pin this key under policy \"{policy}\"? [y/N] ")) {
        io.err("awui peer accept: not accepted; the request stays pending");
        return Ok(EXIT_FAILED);
    }
    read.pins().set_inbound(key, name, &policy, "accept", now_ms())?;
    io.out(&format!("Accepted {name} (policy {policy}). It takes effect on the peer's next call."));
    Ok(EXIT_OK)
}

/// `awui peer test <name>`: the link comes up, peer.info is asked, nothing more.
async fn test_command(io: &mut PeerIo<'_>, read: &Read, name: &str) -> u8 {
    let connection = match connector(read, io.env).connect(name, false).await {
        Ok(connection) => connection,
        Err(error) => { io.err(&format!("awui peer test: {}", error.message)); return EXIT_FAILED; }
    };
    let info = connection.request("peer.info", json!({})).await;
    connection.close().await;
    let info = match info { Ok(info) => info, Err(error) => { io.err(&format!("awui peer test: {}", error.message())); return EXIT_FAILED; } };
    let field = |key: &str, fallback: &str| info.get(key).filter(|value| !value.is_null()).map_or_else(|| fallback.to_string(), js_string);
    let list = |key: &str| match info.get(key).and_then(Value::as_array) { Some(items) if !items.is_empty() => items.iter().map(js_string).collect::<Vec<_>>().join(", "), _ => "none".into() };
    io.out(&format!("peer: {}", field("name", name)));
    io.out(&format!("node id: {}", field("nodeId", "?")));
    io.out(&format!("harnesses: {}", list("harnesses")));
    io.out(&format!("roots: {}", list("roots")));
    io.out(&format!("ceiling: {}", field("ceiling", "?")));
    io.out(&format!("approvals at: {}", field("approvalsAt", "?")));
    io.out(&format!("max tasks: {}", field("maxTasks", "?")));
    EXIT_OK
}

// ----- bootstrap -----

/// The built-in policies a bootstrap may write on the target: a custom policy name would arrive
/// there with no caps at all, a silent floor.
const BOOTSTRAP_POLICIES: [&str; 3] = ["none", "worker", "peer"];
/// The one repository `git clone` installs from, when --repo does not name another.
const BOOTSTRAP_REPO: &str = "https://github.com/drishal/awui.git";
const BOOTSTRAP_DIR: &str = "~/.local/share/awui";
const BOOTSTRAP_BIN: &str = "~/.local/bin/awui";
/// The public keys the bootstrap looks for on this machine (the leader), in order.
const BOOTSTRAP_KEY_FILES: [&str; 3] = ["id_ed25519.pub", "id_ecdsa.pub", "id_rsa.pub"];

/// One string as YAML needs it: double-quoted with the two escapes YAML's double-quoted style allows.
fn yaml_scalar(value: &str) -> Result<String, String> {
    if value.chars().any(|c| (c as u32) < 0x20 || c as u32 == 0x7f) {
        return Err(format!("a bootstrap value must be printable text: {}", serde_json::to_string(&value.chars().take(32).collect::<String>()).unwrap_or_default()));
    }
    Ok(format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\"")))
}

/// An ssh public key line (`type key comment…`) held to the two argv-safe fields the authorized_keys line needs.
fn parse_public_key(raw: &str) -> Option<(String, String)> {
    let parts: Vec<&str> = raw.split_whitespace().collect();
    if parts.len() < 2 { return None; }
    let (kind, key) = (parts[0], parts[1]);
    let kind_ok = (1..=64).contains(&kind.len()) && kind.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    let key_ok = (1..=4096).contains(&key.len()) && key.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'='));
    if !kind_ok || !key_ok { return None; }
    Some((format!("{kind} {key}"), parts[2..].join(" ")))
}

/// The leader's default public key, the first one found under ~/.ssh, or none. HOME comes from
/// the run's own env (TypeScript reads the process's): a test names its own home that way.
fn find_public_key(env: &Env) -> Option<(String, String)> {
    let home = PathBuf::from(env.non_empty("HOME")?);
    BOOTSTRAP_KEY_FILES.iter().find_map(|name| std::fs::read_to_string(home.join(".ssh").join(name)).ok().and_then(|text| parse_public_key(&text)))
}

/// One setup step: a name to print, a note about what it skips, and the remote script itself.
struct BootstrapStep { name: &'static str, note: Option<&'static str>, script: String }

/// `awui peer bootstrap <ssh-dest>`: the commands that turn a plain ssh destination into a mesh
/// worker, printed first, always; run only with --run, after showing them and asking, one ssh
/// invocation per step with the script as one argv word (never a local shell line).
fn bootstrap_command(io: &mut PeerIo<'_>, rest: &[String]) -> Result<u8, String> {
    let fail_usage = |io: &mut PeerIo<'_>, message: &str| { io.err(&format!("awui peer bootstrap: {message}\n\n{PEER_USAGE}")); EXIT_USAGE };
    let (words, flags) = match parse_line(rest, &["--policy", "--root", "--repo", "--pubkey"], &["--yes", "-y", "--run"]) { Ok(parsed) => parsed, Err(error) => return Ok(fail_usage(io, &error)) };
    let Some(dest) = words.first().cloned() else { return Ok(fail_usage(io, "bootstrap needs an ssh destination ([user@]host) to set up")) };
    if let Some(extra) = words.get(1) { return Ok(fail_usage(io, &format!("unexpected word {extra}"))); }
    let policy = flags.policy.clone().unwrap_or_else(|| "worker".into());
    if !BOOTSTRAP_POLICIES.contains(&policy.as_str()) {
        return Ok(fail_usage(io, &format!("--policy must be a built-in mesh policy ({}); a policy of another name needs the full caps spelled out in the target's config.yml by hand", BOOTSTRAP_POLICIES.join(", "))));
    }
    let root = flags.root.clone().unwrap_or_else(|| "~/code".into());
    let repo = flags.repo.clone().unwrap_or_else(|| BOOTSTRAP_REPO.into());
    if let Err(error) = check_ssh_dest(&dest, None) { return Ok(fail_usage(io, &error)); }
    // TypeScript's expandRoot: the root must be ~, ~/…, or absolute, and hold no NUL.
    if root.contains('\0') { return Ok(fail_usage(io, "--root: A mesh policy root contains a NUL byte")); }
    if !(root == "~" || root.starts_with("~/") || Path::new(&root).is_absolute()) {
        return Ok(fail_usage(io, &format!("--root: A mesh policy root must be absolute or start with ~: \"{root}\"")));
    }
    for (name, value) in [("--root", &root), ("--repo", &repo)] {
        if shell_quote(value).is_err() { return Ok(fail_usage(io, &format!("{name} must be one printable line (no newline or NUL)"))); }
        if value.encode_utf16().count() > 4096 { return Ok(fail_usage(io, &format!("{name} is longer than 4096 characters"))); }
    }
    let read = match settings(io.env) { Ok(read) => read, Err(error) => { io.err(&format!("awui peer bootstrap: {error}")); return Ok(EXIT_CONFIG); } };
    // The name the forced command pins the caller under is this machine's own mesh name, exactly as a link would present it.
    let leader = read.local_name();
    let q = |value: &str| shell_quote(value);

    // Step 1: the checkout and the build, skipped by the step itself when the binary is already there.
    let install = [
        "mkdir -p ~/.local/bin ~/.local/share".to_string(),
        format!("if [ ! -x {BOOTSTRAP_BIN} ]; then"),
        format!("  git clone {} {BOOTSTRAP_DIR}", q(&repo)?),
        format!("  (cd {BOOTSTRAP_DIR} && npm ci && npm run build)"),
        format!("  ln -sf {BOOTSTRAP_DIR}/bin/awui {BOOTSTRAP_BIN}"),
        "fi".to_string(),
    ].join("\n");
    // Step 2: the mesh block, appended only when config.yml has no mesh block yet.
    let root_yaml = match yaml_scalar(&root) { Ok(value) => value, Err(error) => { io.err(&format!("awui peer: {error}")); return Ok(EXIT_FAILED); } };
    let config = [
        "mkdir -p ~/.config/awui".to_string(),
        "grep -qs '^mesh:' ~/.config/awui/config.yml || cat >> ~/.config/awui/config.yml <<'AWUI-MESH'".to_string(),
        "mesh:".to_string(),
        "  enabled: true".to_string(),
        "  policies:".to_string(),
        format!("    {policy}:"),
        format!("      roots: [{root_yaml}]"),
        "AWUI-MESH".to_string(),
    ].join("\n");
    // Step 3: the forced command. The line ends in a marker this step's grep finds, so
    // re-running never appends a second copy; $HOME expands under the target user's own shell.
    let public_key = match &flags.pubkey {
        Some(file) => {
            // An explicit key is read from one file: a value the parser refuses is a usage error.
            if file.contains('\0') { return Ok(fail_usage(io, "--pubkey: the path holds a NUL byte")); }
            let text = match std::fs::read_to_string(file) { Ok(text) => text, Err(error) => return Ok(fail_usage(io, &format!("--pubkey: {error}"))) };
            match parse_public_key(&text) { Some(key) => Some(key), None => return Ok(fail_usage(io, &format!("--pubkey: {file} does not hold one ssh public key line (\"type key comment\")"))) }
        }
        None => find_public_key(io.env),
    };
    let forced_command = format!("$HOME/.local/bin/awui peer serve-stdio --policy {} --peer {}", q(&policy)?, q(&leader)?);
    let authorized_keys = match &public_key {
        None => None,
        Some((key, comment)) => {
            let line = format!("restrict,command=\"{forced_command}\" {key}{} awui-mesh {leader}", if comment.is_empty() { String::new() } else { format!(" {comment}") });
            Some([
                "mkdir -p ~/.ssh && chmod 700 ~/.ssh".to_string(),
                "touch ~/.ssh/authorized_keys && chmod 600 ~/.ssh/authorized_keys".to_string(),
                format!("grep -qF {} ~/.ssh/authorized_keys || printf '%s\\n' {} >> ~/.ssh/authorized_keys", q(&format!("awui-mesh {leader}"))?, q(&line)?),
            ].join("\n"))
        }
    };
    let steps = [
        BootstrapStep { name: "1 — install awui", note: None, script: install },
        BootstrapStep { name: "2 — turn the mesh on in config.yml", note: Some("the step appends nothing when a mesh block is already there; check it by hand (it may be off, or lack the policy's roots)"), script: config },
        match authorized_keys {
            None => BootstrapStep { name: "3 — bind an ssh key to the worker", note: Some("no public key was found under ~/.ssh here; add the forced-command line to the target's authorized_keys by hand"), script: String::new() },
            Some(script) => BootstrapStep { name: "3 — bind an ssh key to the worker", note: None, script },
        },
    ];
    io.out(&format!("awui peer bootstrap: set up {dest} as a mesh worker for {leader} (policy {policy}, root {root})"));
    io.out("");
    io.out(&format!("Run these on {dest} as the user the leader will ssh in as:"));
    io.out("");
    for step in &steps {
        io.out(&format!("# step {}", step.name));
        io.out(&step.script);
        io.out("");
    }
    io.out(&format!("Then, on this machine, add the peer to config.yml (mesh.peers: name, ssh {dest}) and run `awui peer add <name>`; with the forced-command key the worker pins this machine's key on first contact, so no `accept` is needed over there."));
    io.out("ssh runs the steps with BatchMode, so the key must already be accepted on the target.");
    if !flags.run { return Ok(EXIT_OK); }
    if !confirmed(io, flags.yes, &format!("Run these steps on {dest} over ssh now? [y/N] ")) {
        io.err("awui peer bootstrap: not run; the commands are printed above");
        return Ok(EXIT_FAILED);
    }
    for step in &steps {
        if step.script.is_empty() {
            io.err(&format!("awui peer bootstrap: skipped \"step {}\" ({})", step.name, step.note.unwrap_or_default()));
            continue;
        }
        let argv = match ssh_remote_argv(&dest, None, &step.script) { Ok(argv) => argv, Err(error) => { io.err(&format!("awui peer bootstrap: {error}")); return Ok(EXIT_FAILED); } };
        io.err(&format!("awui peer bootstrap: running \"step {}\" on {dest}…", step.name));
        let _ = io.out.flush();
        let code = match io.run_step.as_mut() { Some(run_step) => run_step(&argv), None => default_run_step(&argv) };
        if code != 0 {
            io.err(&format!("awui peer bootstrap: \"step {}\" exited {code}; stopped before the next step", step.name));
            return Ok(EXIT_FAILED);
        }
    }
    io.out("Done. The worker's mesh turns on the next time its awui service (or a serve-stdio link) starts.");
    Ok(EXIT_OK)
}

/// One ssh step, real: spawned argv-only, this process's stdio passed through. A step that
/// could not start, or died to a signal, reads as 1, as Node's `code ?? 1` does.
fn default_run_step(argv: &[String]) -> i32 {
    let Some((program, args)) = argv.split_first() else { return 1 };
    std::process::Command::new(program).args(args).status().ok().and_then(|status| status.code()).unwrap_or(1)
}

// ----- serve-stdio -----

/// What a harness's discovery costs (it may run a binary): asked off the async workers.
struct AdapterDiscovery { adapters: Vec<Arc<dyn Adapter>> }
impl awui_mesh::host::Discovery for AdapterDiscovery {
    fn available<'a>(&'a self, harness: &'a str) -> std::pin::Pin<Box<dyn std::future::Future<Output = bool> + Send + 'a>> {
        Box::pin(async move {
            let Some(adapter) = self.adapters.iter().find(|adapter| adapter.id() == harness).cloned() else { return false };
            tokio::task::spawn_blocking(move || adapter.status().available).await.unwrap_or(false)
        })
    }
}

/// The settings a link checks on every request, re-read from config.yml at most every 2 s.
/// A config.yml broken since startup keeps the last good answer, as TypeScript's reread does.
fn settings_hook(env: Env, state_dir: PathBuf, first: Option<MeshFileConfig>) -> awui_mesh::serve::Hook {
    let effective = move |mesh: &Option<MeshFileConfig>, env: &Env| -> MeshSettings {
        match mesh.as_ref().filter(|mesh| mesh_enabled(Some(mesh), env)) { Some(mesh) => mesh.effective(), None => MeshFileConfig::default().effective() }
    };
    let cache = Mutex::new((Instant::now(), effective(&first, &env)));
    Arc::new(move || {
        let mut cached = cache.lock().map_err(|_| "the mesh settings cache was poisoned".to_string())?;
        if cached.0.elapsed() >= Duration::from_secs(2) {
            cached.0 = Instant::now();
            let fresh = read_user_config(config_dir(&env).as_deref()).ok().map(|raw| raw.and_then(|read| parse_mesh(read.config.mesh.as_ref().unwrap_or(&serde_norway::Value::Null)).ok()).flatten());
            if let Some(mesh) = fresh { cached.1 = effective(&mesh, &env); }
        }
        Ok(awui_mesh::serve::Settings { settings: cached.1.clone(), pins: PinBook::new(state_dir.join("mesh").join("pins.json")), peers_file: state_dir.join("mesh").join("peers.json") })
    })
}

/// `awui peer serve-stdio [--peer <name>] [--policy <p>] [--ephemeral] [--attach]`: the worker
/// end of an SSH or docker exec link. Protocol only on stdout, every log line on stderr, and a
/// refusal (78) when the mesh is off. Unless --ephemeral, it first attaches to a running awui
/// service's socket so tasks outlive this session; with none it serves in-process (tasks end
/// with the link), and --attach turns that fallback into 75 instead.
async fn serve_stdio(args: &[String], io: &mut PeerIo<'_>) -> u8 {
    let (mut peer, mut policy, mut ephemeral, mut attach) = (None, None, false, false);
    let mut at = 0;
    while at < args.len() {
        let arg = args[at].as_str();
        at += 1;
        match arg {
            "--peer" | "--policy" => {
                let Some(value) = args.get(at) else { io.err(&format!("awui peer serve-stdio: {arg} needs a value")); return EXIT_USAGE };
                at += 1;
                if arg == "--peer" { peer = Some(value.clone()) } else { policy = Some(value.clone()) }
            }
            "--ephemeral" => ephemeral = true,
            "--attach" => attach = true,
            other => { io.err(&format!("awui peer serve-stdio: unknown option: {other}")); return EXIT_USAGE; }
        }
    }
    if ephemeral && attach { io.err("awui peer serve-stdio: --ephemeral and --attach disagree: one skips the running service, the other requires it"); return EXIT_USAGE; }
    if peer.is_some() != policy.is_some() { io.err("awui peer serve-stdio: --policy and --peer are the one forced-command form; give both or neither"); return EXIT_USAGE; }
    if let Some(name) = &peer && !valid_name(name) {
        io.err(&format!("awui peer serve-stdio: peer name {} must match {NAME_PATTERN}", serde_json::to_string(name).unwrap_or_default()));
        return EXIT_USAGE;
    }
    let forced = peer.zip(policy).map(|(peer, policy)| ForcedPeer { policy, peer });
    let read = match settings(io.env) { Ok(read) => read, Err(error) => { io.err(&format!("awui peer serve-stdio: {error}")); return EXIT_CONFIG; } };
    if !read.on { io.err(&format!("awui peer serve-stdio: {MESH_OFF_HINT}")); return EXIT_CONFIG; }
    if let Some(forced) = &forced {
        let raw = read.mesh.as_ref().map(|mesh| mesh.policies.clone()).unwrap_or_default();
        match awui_mesh::policy::resolve_policies(&raw) {
            Err(error) => { io.err(&format!("awui peer serve-stdio: {error}")); return EXIT_CONFIG; }
            Ok(policies) if !policies.contains_key(&forced.policy) => { io.err(&format!("awui peer serve-stdio: no mesh policy named \"{}\"", forced.policy)); return EXIT_USAGE; }
            Ok(_) => {}
        }
    }
    // Unless --ephemeral, the link prefers a running awui service over a fresh in-process serve,
    // so its tasks outlive this SSH session. The forced pair rides the one prologue line.
    #[cfg(unix)]
    if !ephemeral {
        let env = io.env;
        let path = awui_mesh::attach::socket_path(env.get("AWUI_MESH_SOCKET").map(std::ffi::OsStr::new), env.get("XDG_RUNTIME_DIR").map(std::ffi::OsStr::new), read.state_dir());
        let mut prepared = true;
        if path == read.state_dir().join("mesh").join("attach.sock") {
            // The state-folder fallback is made private before it is used, as TypeScript's socketPath does.
            use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
            let dir = read.state_dir().join("mesh");
            let made = std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&dir).and_then(|()| std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)));
            if let Err(error) = made { io.err(&format!("awui peer serve-stdio: the attach socket could not be prepared: {error}")); prepared = false; }
        }
        if prepared {
            match awui_mesh::attach::connect_and_pipe(&path, forced.clone(), tokio::io::stdin(), tokio::io::stdout(), awui_mesh::attach::CONNECT_TIMEOUT).await {
                // A daemon-side refusal arrives as "closed by the service": exit 1, unlike a session that simply finished.
                Ok(closed) => return if closed.await == "closed" { EXIT_OK } else { EXIT_FAILED },
                Err(reason) if attach => { io.err(&format!("awui peer serve-stdio: no running awui service to attach to ({reason})")); return EXIT_TEMPFAIL; }
                Err(_) => {}
            }
        } else if attach {
            io.err("awui peer serve-stdio: no running awui service to attach to");
            return EXIT_TEMPFAIL;
        }
        io.err(awui_mesh::attach::ATTACH_FALLBACK_NOTE);
        let _ = io.err.flush();
    }
    #[cfg(not(unix))]
    if attach { io.err("awui peer serve-stdio: no running awui service to attach to"); return EXIT_TEMPFAIL; }
    let dir = read.state_dir().to_path_buf();
    let identity = match tokio::task::spawn_blocking(move || Identity::load_or_create(&dir)).await.map_err(|error| error.to_string()).and_then(|loaded| loaded) {
        Ok(identity) => Arc::new(identity),
        Err(error) => { io.err(&format!("awui peer serve-stdio: the mesh identity could not be loaded: {error}")); return EXIT_FAILED; }
    };
    // This link's own chats and harnesses: nothing outlives it (P1's ephemeral worker).
    let (adapters, _) = awui_harness::registry::adapters(&read.config, io.env);
    let chats = Arc::new(awui_harness::chats::Chats::new());
    chats.set_self();
    for adapter in &adapters { chats.install_adapter(adapter.clone()); }
    let discovery = Arc::new(AdapterDiscovery { adapters: adapters.clone() });
    let host = Arc::new(awui_mesh::task_lifecycle::MeshTaskHost::new(chats, adapters, discovery, read.config.home.clone()));
    let name = read.local_name();
    let hook = settings_hook(io.env.clone(), read.state_dir().to_path_buf(), read.mesh.clone());
    let service = awui_mesh::serve::MeshService::new(identity, name, read.config.home.clone(), hook)
        .with_discovery(host.clone())
        .with_task_host(host.clone())
        .with_audit(awui_mesh::audit::AuditLog::new(Some(read.state_dir().join("mesh").join("audit.jsonl"))));
    let reason = awui_mesh::serve::serve_link_forced(Arc::new(service), tokio::io::join(tokio::io::stdin(), tokio::io::stdout()), forced).await;
    // A P1 link is ephemeral: every chat it opened dies with it.
    host.dispose_all("the link ended").await;
    if reason == "eof" || reason == "closed" { EXIT_OK } else { EXIT_FAILED }
}

// The TypeScript suite tests/unit/mesh-cli.test.ts, ported: the command line's strictness, the
// mesh-off answers, what `status` may print, accept's refusals, `remove`, `log` and `bootstrap`.
// Every run gets its own temp HOME, config and state folders through Env; nothing real is read.
#[cfg(test)]
mod tests {
    use super::*;

    struct Root(PathBuf);
    impl Root {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!("awui-peer-cli-{}", rand::random::<u64>()));
            std::fs::create_dir_all(root.join("home")).unwrap();
            std::fs::create_dir_all(root.join("config")).unwrap();
            Self(root)
        }
        fn state(&self) -> PathBuf { self.0.join("state") }
        /// A config.yml that turns the mesh on, with one configured ssh peer (TypeScript's meshOnDir).
        fn mesh_on(&self) -> &Self { self.config("mesh:\n  enabled: true\n  name: leader-box\n  peers:\n    - name: lab\n      ssh: user@lab-box\n") }
        fn config(&self, text: &str) -> &Self { std::fs::write(self.0.join("config").join("config.yml"), text).unwrap(); self }
        fn env(&self, configured: bool) -> Env {
            let home = self.0.join("home");
            let config = if configured { self.0.join("config").to_string_lossy().into_owned() } else { String::new() };
            Env::from_pairs(&[("HOME", &home.to_string_lossy()), ("AWUI_CONFIG_DIR", &config), ("AWUI_STATE_DIR", &self.state().to_string_lossy()), ("AWUI_MESH", "")])
        }
        fn pins(&self) -> PinBook { PinBook::new(self.state().join("mesh").join("pins.json")) }
    }
    impl Drop for Root { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }

    #[derive(Default)]
    struct Ran { code: u8, out: String, err: String, questions: Vec<String>, steps: Vec<Vec<String>> }

    /// One run with collectors; `answer` is the terminal's reply (none: no terminal), `step` each ssh step's exit.
    fn run_with(env: &Env, args: &[&str], answer: Option<&str>, step: impl Fn(usize) -> i32) -> Ran {
        let args: Vec<String> = args.iter().map(|arg| (*arg).to_string()).collect();
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let mut questions = Vec::new();
        let mut steps = Vec::new();
        let mut ask = |question: &str| { questions.push(question.to_string()); answer.unwrap_or_default().to_string() };
        let mut run_step = |argv: &[String]| { steps.push(argv.to_vec()); step(steps.len()) };
        let ask: Option<&mut dyn FnMut(&str) -> String> = if answer.is_some() { Some(&mut ask) } else { None };
        let code = run(&args, &mut PeerIo { env, out: &mut out, err: &mut err, ask, run_step: Some(&mut run_step) });
        Ran { code, out: String::from_utf8(out).unwrap(), err: String::from_utf8(err).unwrap(), questions, steps }
    }
    fn ran(env: &Env, args: &[&str]) -> Ran { run_with(env, args, None, |_| 0) }
    /// A fresh node's public key.
    fn key() -> [u8; 32] { *Identity::generate().public_key() }
    fn tls_peer(name: &str, address: &str) -> PeerEntry {
        PeerEntry { name: name.into(), ssh: None, docker: None, tls: Some(address.into()), ssh_opts: None, awui_path: None, engine: None, inbound_policy: None }
    }

    #[test]
    fn a_wrong_line_is_usage_on_stderr_with_exit_2_and_nothing_on_stdout() {
        let root = Root::new();
        let env = root.env(false);
        let lines: [&[&str]; 14] = [&[], &["bogus"], &["add"], &["add", "lab", "--nope"], &["test", "lab", "extra"], &["remove", "a/b"], &["log", "--tail", "soon"], &["status", "stray"],
            &["cat", "lab"], &["cat", "lab", "/x", "--nope"], &["tasks"], &["tasks", "lab", "extra"], &["log", "stray"], &["accept", "lab", "--policy"]];
        for line in lines {
            let ran = ran(&env, line);
            assert_eq!(ran.code, EXIT_USAGE, "{line:?}: {}", ran.err);
            assert!(ran.err.contains("Usage"), "{line:?}: {}", ran.err);
            assert_eq!(ran.out, "", "{line:?}");
        }
        assert!(!root.state().exists());
    }

    #[test]
    fn help_prints_the_usage_on_stdout_word_for_word() {
        let root = Root::new();
        let ran = ran(&root.env(false), &["--help"]);
        assert_eq!(ran.code, EXIT_OK);
        assert_eq!(ran.out, format!("{PEER_USAGE}\n"));
        for command in ["peer ls <name> <path>", "peer cat <name> <path>", "peer tasks <name>"] { assert!(ran.out.contains(command)); }
    }

    #[test]
    fn the_commands_not_ported_yet_say_so_with_exit_1() {
        let root = Root::new();
        for command in NOT_PORTED {
            let ran = ran(&root.env(false), &[command]);
            assert_eq!((ran.code, ran.out.as_str()), (EXIT_FAILED, ""));
            assert_eq!(ran.err, format!("awui peer {command}: not available in this build yet\n"));
        }
    }

    #[test]
    fn with_the_mesh_off_the_readers_answer_and_the_link_commands_refuse_with_78() {
        let root = Root::new();
        for line in [&["status"][..], &["list"], &["log"]] {
            let ran = ran(&root.env(false), line);
            assert_eq!(ran.code, EXIT_OK, "{line:?}");
            assert_eq!(ran.out, format!("mesh: off\n  {MESH_OFF_HINT}\n"));
        }
        for line in [&["add", "lab"][..], &["test", "lab"], &["accept", "lab", "--policy", "worker"], &["cat", "lab", "/srv/proj/notes.md"], &["tasks", "lab"]] {
            let ran = ran(&root.env(false), line);
            assert_eq!(ran.code, EXIT_CONFIG, "{line:?}");
            assert!(ran.err.contains("mesh.enabled: true"), "{line:?}: {}", ran.err);
        }
        // Off creates nothing: no identity is made just to look.
        assert!(!root.state().join("mesh").exists());
    }

    #[test]
    fn awui_mesh_0_turns_a_configured_mesh_off_for_the_cli() {
        let root = Root::new();
        root.mesh_on();
        let mut env = root.env(true);
        env.set("AWUI_MESH", "0");
        assert_eq!(ran(&env, &["status"]).out, format!("mesh: off\n  {MESH_OFF_HINT}\n"));
        assert_eq!(ran(&env, &["test", "lab"]).code, EXIT_CONFIG);
    }

    #[test]
    fn a_broken_config_is_78_with_its_own_words() {
        let root = Root::new();
        root.config("mesh:\n  enabled: true\n  max_hops: 3\n");
        let ran = ran(&root.env(true), &["status"]);
        assert_eq!(ran.code, EXIT_CONFIG);
        assert!(ran.err.starts_with("awui peer status: ") && ran.err.contains("mesh.max_hops is the literal 1"), "{}", ran.err);
    }

    #[test]
    fn status_names_the_node_by_id_and_public_key_and_never_private_material() {
        let root = Root::new();
        root.mesh_on();
        let ran = ran(&root.env(true), &["status"]);
        assert_eq!((ran.code, ran.err.as_str()), (EXIT_OK, ""));
        let identity = Identity::load(&root.state()).unwrap();
        let lines: Vec<&str> = ran.out.lines().collect();
        assert_eq!(lines, [
            "mesh: on".to_string(), "name: leader-box".into(), format!("node id: {}", identity.node_id()), format!("public key: {}", public_key_of(identity.public_key())),
            "configured peers: lab (ssh)".into(), "outbound pins: none".into(), "inbound pins: none".into(), "pending requests: none".into(),
        ]);
        assert!(!ran.out.to_uppercase().contains("PRIVATE"));
    }

    #[test]
    fn status_and_list_name_tls_peers_and_the_saved_ones() {
        let root = Root::new();
        root.config("mesh:\n  enabled: true\n  name: leader-box\n  peers:\n    - name: tls-lab\n      tls: 127.0.0.1:4784\n");
        PeerStore::new(root.state().join("mesh").join("peers.json")).add(tls_peer("joined-box", "10.0.0.9:4784")).unwrap();
        let status = ran(&root.env(true), &["status"]);
        assert!(status.out.contains("configured peers: tls-lab (tls), joined-box (tls)"), "{}", status.out);
        let listed = ran(&root.env(true), &["list"]);
        assert_eq!(listed.out, "tls-lab  tls 127.0.0.1:4784  not pinned\njoined-box  tls 10.0.0.9:4784  not pinned\n");
    }

    #[test]
    fn accept_refuses_a_missing_request_an_unknown_policy_and_a_contested_name() {
        let root = Root::new();
        root.mesh_on();
        let env = root.env(true);
        let missing = ran(&env, &["accept", "lab", "--policy", "worker", "--yes"]);
        assert_eq!(missing.code, EXIT_FAILED);
        assert!(missing.err.contains("no pending request from \"lab\""));
        let unknown = ran(&env, &["accept", "lab", "--policy", "nowhere"]);
        assert_eq!(unknown.code, EXIT_CONFIG);
        assert_eq!(unknown.err, "awui peer accept: no mesh policy named \"nowhere\" (have: none, worker, peer)\n");
        let unspecified = { root.pins().add_pending(key(), "lab", None, now_ms()).unwrap(); ran(&env, &["accept", "lab", "--yes"]) };
        assert_eq!(unspecified.code, EXIT_USAGE);
        assert!(unspecified.err.starts_with("awui: --policy is needed"));

        root.pins().add_pending(key(), "ci", None, now_ms()).unwrap();
        root.pins().add_pending(key(), "ci", None, now_ms()).unwrap();
        let contested = ran(&env, &["accept", "ci", "--policy", "worker", "--yes"]);
        assert_eq!(contested.code, EXIT_FAILED);
        assert!(contested.err.contains("2 pending requests claim the name \"ci\""), "{}", contested.err);
        assert!(root.pins().snapshot().unwrap().inbound.values().all(|pin| pin.name != "ci"));
    }

    #[test]
    fn accept_asks_once_and_pins_the_one_pending_key_or_leaves_it_pending() {
        let root = Root::new();
        root.mesh_on();
        let env = root.env(true);
        let caller = key();
        root.pins().add_pending(caller, "lab", None, now_ms()).unwrap();
        let refused = run_with(&env, &["accept", "lab", "--policy", "worker"], Some("no"), |_| 0);
        assert_eq!(refused.code, EXIT_FAILED);
        assert!(refused.err.contains("not accepted; the request stays pending"));
        let headless = ran(&env, &["accept", "lab", "--policy", "worker"]);
        assert_eq!(headless.code, EXIT_FAILED);
        assert!(headless.err.contains("there is no terminal to ask on; pass --yes for scripts"));
        assert!(root.pins().snapshot().unwrap().inbound.is_empty());

        let accepted = run_with(&env, &["accept", "lab", "--policy", "worker"], Some(" Yes\n"), |_| 0);
        assert_eq!(accepted.code, EXIT_OK, "{}", accepted.err);
        assert_eq!(accepted.questions, ["Accept and pin this key under policy \"worker\"? [y/N] "]);
        let identity = Identity::load(&root.state()).unwrap();
        assert!(accepted.out.contains(&format!("SAS: {}", sas_of(&caller, identity.public_key(), awui_mesh::handshake::SAS_CONTEXT))));
        assert!(accepted.out.ends_with("Accepted lab (policy worker). It takes effect on the peer's next call.\n"));
        let pin = root.pins().snapshot().unwrap().inbound.into_values().next().unwrap();
        assert_eq!((pin.name.as_str(), pin.policy.as_str(), pin.via.as_str(), pin.public_key), ("lab", "worker", "accept", public_key_of(&caller)));
    }

    #[test]
    fn remove_drops_every_pin_under_the_name_and_the_saved_entry() {
        let root = Root::new();
        let pins = root.pins();
        let lab = key();
        pins.set_outbound("lab", lab, 1).unwrap();
        pins.set_inbound(lab, "lab", "worker", "accept", 1).unwrap();
        pins.add_pending(key(), "lab", None, now_ms()).unwrap();
        pins.set_outbound("ci", key(), 1).unwrap();
        let saved = PeerStore::new(root.state().join("mesh").join("peers.json"));
        saved.add(tls_peer("joined", "10.0.0.9:4784")).unwrap();
        pins.set_outbound("joined", key(), 1).unwrap();

        let ran_lab = ran(&root.env(false), &["remove", "lab"]);
        assert_eq!(ran_lab.code, EXIT_OK);
        assert_eq!(ran_lab.out, "Forgot lab: its outbound, inbound and pending pins are dropped here. It takes effect on the peer's next call.\n");
        let after = pins.snapshot().unwrap();
        assert_eq!(after.outbound.keys().collect::<Vec<_>>(), ["ci", "joined"]);
        assert!(after.inbound.is_empty() && after.pending.is_empty());

        let ran_joined = ran(&root.env(false), &["remove", "joined"]);
        assert_eq!(ran_joined.code, EXIT_OK);
        assert!(ran_joined.out.contains("saved peer entry is gone"));
        assert!(saved.read().unwrap().is_empty());
    }

    #[test]
    fn remove_says_a_config_peer_is_still_listed_there() {
        let root = Root::new();
        root.mesh_on();
        let ran = ran(&root.env(true), &["remove", "LAB"]);
        assert_eq!(ran.out.lines().nth(1), Some("  LAB is still listed under mesh.peers in config.yml: that file is yours, so edit it to stop reaching that machine."));
    }

    #[test]
    fn log_prints_the_audit_tail_oldest_first_and_filters_by_peer() {
        let root = Root::new();
        root.mesh_on();
        let audit = awui_mesh::audit::AuditLog::new(Some(root.state().join("mesh").join("audit.jsonl")));
        let entry = |peer: &str, method: &str, decision: &str, outcome: Option<&str>| awui_mesh::audit::AuditEntry { ts: 0, peer: Some(peer.into()), method: method.into(), target: None, decision: decision.into(), outcome: outcome.map(Into::into), detail: None };
        audit.append(entry("lab", "task.open", "allow", Some("rt_1")), 0).unwrap();
        audit.append(entry("ci", "peer.info", "deny", None), 1000).unwrap();
        let all = ran(&root.env(true), &["log", "--tail", "10"]);
        assert_eq!(all.out, "1970-01-01T00:00:00.000Z  lab  task.open  allow  rt_1\n1970-01-01T00:00:01.000Z  ci  peer.info  deny\n");
        let one = ran(&root.env(true), &["log", "--peer", "ci"]);
        assert_eq!(one.out.lines().count(), 1);
        assert!(one.out.contains("peer.info"));
        let none = ran(&root.env(true), &["log", "--peer", "nobody"]);
        assert_eq!(none.out, "The audit log has no entries for peer \"nobody\".\n");
    }

    #[test]
    fn add_needs_the_peer_in_config_yml_first() {
        let root = Root::new();
        root.mesh_on();
        let ran = ran(&root.env(true), &["add", "elsewhere", "--yes"]);
        assert_eq!(ran.code, EXIT_FAILED);
        assert_eq!(ran.err, "awui peer add: no mesh peer called \"elsewhere\" is configured. Add to config.yml first:\n\nmesh:\n  peers:\n    - name: elsewhere\n      ssh: user@host        # or docker: container\n");
    }

    #[test]
    fn bootstrap_prints_the_commands_with_the_hostile_parts_quoted_and_runs_nothing() {
        let root = Root::new();
        root.mesh_on();
        let key_file = root.0.join("id_ed25519.pub");
        std::fs::write(&key_file, "ssh-ed25519 AAAA test-key comment\n").unwrap();
        let hostile = "/srv/wo'rked; rm -rf ~";
        let ran = ran(&root.env(true), &["bootstrap", "drishal@lab-box", "--root", hostile, "--pubkey", &key_file.to_string_lossy()]);
        assert_eq!(ran.code, EXIT_OK, "{}", ran.err);
        assert!(ran.out.contains("git clone 'https://github.com/drishal/awui.git'"));
        assert!(ran.out.contains("roots: [\"/srv/wo'rked; rm -rf ~\"]"));
        assert!(ran.out.contains("restrict,command=\"$HOME/.local/bin/awui peer serve-stdio --policy '\\''worker'\\'' --peer '\\''leader-box'\\''\" ssh-ed25519 AAAA test-key comment awui-mesh leader-box"), "{}", ran.out);
        assert!(ran.out.contains("grep -qF 'awui-mesh leader-box' ~/.ssh/authorized_keys"));
        assert!(ran.steps.is_empty() && !ran.err.contains("running"));
    }

    #[test]
    fn bootstrap_without_a_key_under_home_says_step_3_is_by_hand() {
        let root = Root::new();
        root.mesh_on();
        let ran = run_with(&root.env(true), &["bootstrap", "drishal@lab-box", "--run"], Some("y"), |_| 0);
        assert_eq!(ran.code, EXIT_OK, "{}", ran.err);
        assert_eq!(ran.steps.len(), 2);
        assert!(ran.err.contains("skipped \"step 3 — bind an ssh key to the worker\" (no public key was found under ~/.ssh here"));
    }

    #[test]
    fn bootstrap_refuses_bad_lines_with_usage() {
        let root = Root::new();
        let lines: [&[&str]; 7] = [&["bootstrap", "--evil", "x"], &["bootstrap", "-lab"], &["bootstrap", "drishal@lab", "--root", "relative/path"], &["bootstrap", "drishal@lab", "--policy", "custom"],
            &["bootstrap", "drishal@lab", "stray"], &["bootstrap"], &["bootstrap", "drishal@lab", "--repo", "line1\nline2"]];
        for line in lines {
            let ran = ran(&root.env(false), line);
            assert_eq!(ran.code, EXIT_USAGE, "{line:?}: {}", ran.err);
            assert!(ran.err.contains("Usage"), "{line:?}");
            assert_eq!(ran.out, "", "{line:?}");
        }
    }

    #[test]
    fn bootstrap_run_asks_then_runs_each_step_as_ssh_argv_and_stops_at_a_failure() {
        let root = Root::new();
        root.mesh_on();
        std::fs::create_dir_all(root.0.join("home").join(".ssh")).unwrap();
        std::fs::write(root.0.join("home").join(".ssh").join("id_ed25519.pub"), "ssh-ed25519 AAAA me@here\n").unwrap();
        let env = root.env(true);
        let ok = run_with(&env, &["bootstrap", "drishal@lab-box", "--run"], Some("y"), |_| 0);
        assert_eq!(ok.code, EXIT_OK, "{}", ok.err);
        assert_eq!(ok.questions, ["Run these steps on drishal@lab-box over ssh now? [y/N] "]);
        assert_eq!(ok.steps.len(), 3);
        for argv in &ok.steps {
            assert_eq!(&argv[..9], ["ssh", "-T", "-o", "BatchMode=yes", "-o", "ServerAliveInterval=15", "-o", "ServerAliveCountMax=4", "--"]);
            assert_eq!(argv[9], "drishal@lab-box");
            assert_eq!(argv.len(), 11);
        }
        let headless = ran(&env, &["bootstrap", "drishal@lab-box", "--run"]);
        assert_eq!(headless.code, EXIT_FAILED);
        assert!(headless.steps.is_empty() && headless.err.contains("not run"));
        let failing = run_with(&env, &["bootstrap", "drishal@lab-box", "--run"], Some("y"), |n| if n == 1 { 3 } else { 0 });
        assert_eq!(failing.code, EXIT_FAILED);
        assert_eq!(failing.steps.len(), 1);
        assert!(failing.err.contains("\"step 1 — install awui\" exited 3; stopped before the next step"));
    }

    #[test]
    fn serve_stdio_judges_its_line_before_anything_else() {
        let root = Root::new();
        let env = root.env(false);
        for (line, message) in [
            (&["serve-stdio", "--peer"][..], "awui peer serve-stdio: --peer needs a value\n"),
            (&["serve-stdio", "--nope"], "awui peer serve-stdio: unknown option: --nope\n"),
            (&["serve-stdio", "--ephemeral", "--attach"], "awui peer serve-stdio: --ephemeral and --attach disagree: one skips the running service, the other requires it\n"),
            (&["serve-stdio", "--peer", "leader-box"], "awui peer serve-stdio: --policy and --peer are the one forced-command form; give both or neither\n"),
            (&["serve-stdio", "--peer", "a/b", "--policy", "worker"], "awui peer serve-stdio: peer name \"a/b\" must match /^[A-Za-z0-9._-]{1,64}$/\n"),
        ] {
            let ran = ran(&env, line);
            assert_eq!((ran.code, ran.err.as_str(), ran.out.as_str()), (EXIT_USAGE, message, ""), "{line:?}");
        }
        let off = ran(&env, &["serve-stdio"]);
        assert_eq!((off.code, off.err.as_str()), (EXIT_CONFIG, "awui peer serve-stdio: the mesh is off on this node; set mesh.enabled: true in awui's config.yml\n"));
        root.mesh_on();
        let unknown = ran(&root.env(true), &["serve-stdio", "--peer", "leader-box", "--policy", "nowhere"]);
        assert_eq!((unknown.code, unknown.err.as_str()), (EXIT_USAGE, "awui peer serve-stdio: no mesh policy named \"nowhere\"\n"));
    }
}
