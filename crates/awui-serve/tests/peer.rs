#![cfg(unix)]
//! `awui peer` end to end, through the real binary: a leader's CLI dials a target over a
//! "docker" transport whose `docker` is a fake script first on the leader's PATH. The script
//! throws the leader's argv away and execs the built binary's `peer serve-stdio` with the
//! target's own folders, the way sshd runs an authorized_keys command: ordinary (no forced
//! pair) or forced (`--policy worker --peer leader-box`). Nothing here reaches a network, a
//! real harness or the developer's own awui: every node lives in its own temp root, and every
//! child gets an explicit env (env_clear first) and is reaped on every path.
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use awui_core::config::{Env, load_config};
use awui_mesh::identity::{Identity, sas_of};
use awui_mesh::store::{PinBook, public_key_of};
use tokio::io::AsyncReadExt;

const BIN: &str = env!("CARGO_BIN_EXE_awui-serve");
const FALLBACK_NOTE: &str = "awui: mesh: no running awui service, serving this link in-process (tasks end with the link)";
/// Long enough for a debug build's cold start on a busy machine; a hang fails rather than blocks.
const CHILD_TIMEOUT: Duration = Duration::from_secs(60);

/// One machine: its own home, config, state and project folders.
struct Node { root: PathBuf }
impl Node {
    fn new(label: &str) -> Self {
        let root = std::env::temp_dir().join(format!("awui-peer-{label}-{}-{}", std::process::id(), rand::random::<u64>()));
        for dir in ["home", "config", "state", "project", "bin"] { std::fs::create_dir_all(root.join(dir)).unwrap(); }
        Self { root }
    }
    fn dir(&self, name: &str) -> PathBuf { self.root.join(name) }
    fn config(&self, text: &str) { std::fs::write(self.dir("config").join("config.yml"), text).unwrap(); }
    /// The env a CLI run on this node gets, and nothing else.
    fn env(&self) -> Vec<(String, String)> {
        let path = format!("{}:/usr/bin:/bin", self.dir("bin").display());
        [("PATH", path), ("HOME", self.dir("home").display().to_string()), ("AWUI_CONFIG_DIR", self.dir("config").display().to_string()),
         ("AWUI_STATE_DIR", self.dir("state").display().to_string()), ("AWUI_HARNESSES", "fake".into()), ("AWUI_FAKE_DELAY_MS", "0".into()),
         // An attach socket no service listens on, unless a test starts one there.
         ("AWUI_MESH_SOCKET", self.socket().display().to_string())]
            .into_iter().map(|(key, value)| (key.to_string(), value)).collect()
    }
    fn socket(&self) -> PathBuf { self.dir("state").join("attach.socket") }
    fn pins(&self) -> PinBook { PinBook::new(self.dir("state").join("mesh").join("pins.json")) }
    fn identity(&self) -> Identity { Identity::load(&self.dir("state")).unwrap() }
    fn stderr_log(&self) -> PathBuf { self.root.join("serve-stdio.log") }
    fn worker_config(&self) {
        self.config(&format!("mesh:\n  enabled: true\n  name: lab-box\n  policies:\n    worker:\n      roots: ['{}']\n      harnesses: ['fake']\n", self.dir("project").display()));
    }
}
impl Drop for Node { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.root); } }

/// The leader: mesh on as `leader-box`, one docker peer called `lab`.
fn leader() -> Node {
    let node = Node::new("leader");
    node.config(&format!("mesh:\n  enabled: true\n  name: leader-box\n  peers:\n    - name: lab\n      docker: box\n      awui_path: {BIN}\n"));
    node
}

/// How the fake `docker` starts the target's worker end.
enum Worker {
    /// `peer serve-stdio`, no forced pair: an ssh key without an authorized_keys command.
    Ordinary,
    /// `peer serve-stdio --policy worker --peer leader-box`: the forced command bootstrap writes.
    Forced,
    /// The leader's own argv after `exec -i box`, verbatim (`… serve-stdio --peer leader-box`).
    Verbatim,
}

/// The fake `docker` on the leader's PATH: it runs the target's worker end with the target's
/// env only (`env -i`), its stderr appended to the target's log (the verbatim one excepted).
fn fake_docker(leader: &Node, target: &Node, worker: Worker) {
    let env = target.env().into_iter().map(|(key, value)| format!("'{key}={value}'")).collect::<Vec<_>>().join(" ");
    let command = match worker {
        Worker::Ordinary => format!("'{BIN}' peer serve-stdio"),
        Worker::Forced => format!("'{BIN}' peer serve-stdio --policy worker --peer leader-box"),
        Worker::Verbatim => "shift 3; exec /usr/bin/env -i ".to_string() + &env + " \"$@\"",
    };
    // The verbatim worker keeps its stderr on the link's pipe: that tail is what the test reads.
    let line = match worker {
        Worker::Verbatim => command,
        _ => format!("exec 2>>'{}'\nexec /usr/bin/env -i {env} {command}", target.stderr_log().display()),
    };
    let script = format!("#!/bin/sh\n# docker exec -i <container> <awui> peer serve-stdio --peer <leader>\n{line}\n");
    let file = leader.dir("bin").join("docker");
    std::fs::write(&file, script).unwrap();
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
}

struct Ran { code: i32, out: String, err: String }

/// One `awui-serve <args>` with exactly this env and the given stdin (null: no terminal),
/// killed and reaped on timeout as on every other path.
async fn run(env: &[(String, String)], args: &[&str], stdin: Option<&[u8]>) -> Ran {
    let mut child = tokio::process::Command::new(BIN).args(args).env_clear().envs(env.iter().map(|(key, value)| (key, value)))
        .stdin(if stdin.is_some() { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::piped())
        .kill_on_drop(true).spawn().unwrap();
    if let Some(bytes) = stdin {
        use tokio::io::AsyncWriteExt;
        let mut pipe = child.stdin.take().unwrap();
        pipe.write_all(bytes).await.unwrap();
        drop(pipe);
    }
    let (mut stdout, mut stderr) = (child.stdout.take().unwrap(), child.stderr.take().unwrap());
    let out = tokio::spawn(async move { let mut text = String::new(); let _ = stdout.read_to_string(&mut text).await; text });
    let err = tokio::spawn(async move { let mut text = String::new(); let _ = stderr.read_to_string(&mut text).await; text });
    let status = match tokio::time::timeout(CHILD_TIMEOUT, child.wait()).await {
        Ok(status) => status.unwrap(),
        Err(_) => {
            let _ = child.kill().await;
            panic!("awui-serve {args:?} did not finish in {CHILD_TIMEOUT:?}");
        }
    };
    Ran { code: status.code().unwrap_or(-1), out: out.await.unwrap(), err: err.await.unwrap() }
}

async fn peer(node: &Node, args: &[&str]) -> Ran {
    let mut line = vec!["peer"];
    line.extend_from_slice(args);
    run(&node.env(), &line, None).await
}

fn log_of(node: &Node) -> String { std::fs::read_to_string(node.stderr_log()).unwrap_or_default() }

/// The six-digit SAS both sides must show for this leader and target.
fn sas(leader: &Node, target: &Node) -> String { sas_of(leader.identity().public_key(), target.identity().public_key(), awui_mesh::handshake::SAS_CONTEXT) }

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ordinary_first_contact_pins_after_confirmation_then_accept_makes_the_link_work() {
    let (leader, target) = (leader(), Node::new("target"));
    target.worker_config();
    std::fs::write(target.dir("project").join("notes.md"), b"line one\n\0binary tail\xff").unwrap();
    fake_docker(&leader, &target, Worker::Ordinary);

    // No terminal and no --yes: the key is shown, never pinned.
    let unasked = peer(&leader, &["add", "lab"]).await;
    assert_eq!(unasked.code, 1, "{}", unasked.err);
    assert!(unasked.out.starts_with("peer: lab\nnode id: "), "{}", unasked.out);
    assert_eq!(unasked.err, "awui: this command asks before it pins, and there is no terminal to ask on; pass --yes for scripts\nawui peer add: not pinned; the peer stays unpinned here\n");
    assert!(leader.pins().snapshot().unwrap().outbound.is_empty());

    let added = peer(&leader, &["add", "lab", "--yes"]).await;
    assert_eq!(added.code, 0, "{}", added.err);
    let target_id = target.identity().node_id();
    assert_eq!(added.out, format!("peer: lab\nnode id: {target_id}\nSAS: {}\nPinned lab ({target_id}).\nOn the target, run: awui peer accept leader-box --policy worker\n", sas(&leader, &target)));
    let pinned = leader.pins().snapshot().unwrap().outbound.remove("lab").unwrap();
    assert_eq!(pinned.public_key, public_key_of(target.identity().public_key()));
    // Each link here ran in-process on the target, and said so on its stderr.
    assert!(log_of(&target).contains(FALLBACK_NOTE), "{}", log_of(&target));

    // Pinned here, but not accepted there: the link is refused with the fix spelled out.
    let early = peer(&leader, &["test", "lab"]).await;
    assert_eq!((early.code, early.err.as_str()), (1, "awui peer test: Peer \"lab\" has not accepted this machine yet. On the target, run: awui peer accept leader-box --policy worker\n"));

    let accepted = peer(&target, &["accept", "leader-box", "--policy", "worker", "--yes"]).await;
    assert_eq!(accepted.code, 0, "{}", accepted.err);
    // Both sides show the same SAS: that comparison is the whole point of the pairing.
    assert_eq!(accepted.out, format!("name: leader-box\nnode id: {}\nSAS: {}\npolicy: worker\nAccepted leader-box (policy worker). It takes effect on the peer's next call.\n", leader.identity().node_id(), sas(&leader, &target)));

    let tested = peer(&leader, &["test", "lab"]).await;
    assert_eq!(tested.code, 0, "{}", tested.err);
    assert_eq!(tested.out, format!("peer: lab-box\nnode id: {target_id}\nharnesses: fake\nroots: {}\nceiling: auto-edit\napprovals at: origin\nmax tasks: 4\n", target.dir("project").display()));

    let tasks = peer(&leader, &["tasks", "lab"]).await;
    assert_eq!((tasks.code, tasks.out.as_str()), (0, "No tasks are live on lab.\n"), "{}", tasks.err);
    let file = target.dir("project").join("notes.md");
    let cat = tokio::process::Command::new(BIN).args(["peer", "cat", "lab", &file.to_string_lossy()]).env_clear().envs(leader.env()).stdin(Stdio::null()).kill_on_drop(true).output();
    let cat = tokio::time::timeout(CHILD_TIMEOUT, cat).await.unwrap().unwrap();
    assert_eq!(cat.status.code(), Some(0), "{}", String::from_utf8_lossy(&cat.stderr));
    assert_eq!(cat.stdout, std::fs::read(&file).unwrap());
    let outside = peer(&leader, &["cat", "lab", "/etc/hostname"]).await;
    assert_eq!(outside.code, 1);
    assert!(outside.err.starts_with("awui peer cat: lab: "), "{}", outside.err);

    let listed = peer(&leader, &["list"]).await;
    assert_eq!(listed.out, "lab  docker box  pinned\n");
    let status = peer(&target, &["status"]).await;
    // The accepted request stays listed until it ages out, as TypeScript's pin store keeps it.
    assert!(status.out.contains("inbound pins: leader-box (policy worker)\npending requests: leader-box\n"), "{}", status.out);
    // The target's audit log saw the leader's calls.
    let log = peer(&target, &["log", "--peer", "leader-box"]).await;
    assert!(log.out.contains("leader-box  peer.info  allow"), "{}", log.out);

    let removed = peer(&leader, &["remove", "lab"]).await;
    assert_eq!(removed.code, 0);
    assert!(removed.out.contains("lab is still listed under mesh.peers in config.yml"));
    assert!(leader.pins().snapshot().unwrap().outbound.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_forced_command_pairs_the_leader_on_first_contact() {
    let (leader, target) = (leader(), Node::new("target"));
    target.worker_config();
    fake_docker(&leader, &target, Worker::Forced);
    let added = peer(&leader, &["add", "lab", "--yes"]).await;
    assert_eq!(added.code, 0, "{}", added.err);
    // Paired on first contact: no accept line, because the forced command already pinned this machine there.
    assert!(added.out.ends_with(&format!("Pinned lab ({}).\n", target.identity().node_id())), "{}", added.out);
    let inbound = target.pins().snapshot().unwrap().inbound.into_values().next().unwrap();
    assert_eq!((inbound.name.as_str(), inbound.policy.as_str(), inbound.via.as_str()), ("leader-box", "worker", "forced"));
    let tested = peer(&leader, &["test", "lab"]).await;
    assert_eq!(tested.code, 0, "{}", tested.err);
    assert!(tested.out.contains("harnesses: fake\n"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_worker_that_never_came_up_explains_itself_through_its_stderr() {
    // The leader's argv names --peer without --policy, which serve-stdio refuses (exit 2), as
    // TypeScript's does: a link with no forced command on the far side needs a wrapper there.
    let (leader, target) = (leader(), Node::new("target"));
    target.worker_config();
    fake_docker(&leader, &target, Worker::Verbatim);
    let added = peer(&leader, &["add", "lab", "--yes"]).await;
    assert_eq!(added.code, 1);
    assert!(added.err.starts_with("awui peer add: "), "{}", added.err);
    // The tail is the worker's stderr as written, its own newline kept (TypeScript's too).
    assert!(added.err.ends_with("\nlab's stderr: awui peer serve-stdio: --policy and --peer are the one forced-command form; give both or neither\n\n"), "{}", added.err);
    assert!(leader.pins().snapshot().unwrap().outbound.is_empty());
    // Without a pin and without add's first contact, the leader refuses before trusting any key.
    let tested = peer(&leader, &["test", "lab"]).await;
    assert_eq!((tested.code, tested.err.as_str()), (1, "awui peer test: This peer has no pinned key, and TOFU is not enabled for this contact\n"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn serve_stdio_attaches_to_a_running_service_before_serving_in_process() {
    let (leader, target) = (leader(), Node::new("target"));
    target.worker_config();
    // The target's own awui service, in this process, listening on the socket its links will find.
    let env = Env::from_pairs(&[
        ("HOST", "127.0.0.1"), ("PORT", "0"),
        ("HOME", target.dir("home").to_str().unwrap()), ("AWUI_CONFIG_DIR", target.dir("config").to_str().unwrap()),
        ("AWUI_STATE_DIR", target.dir("state").to_str().unwrap()), ("WORKSPACE_ROOTS", target.dir("project").to_str().unwrap()),
        ("AWUI_HARNESSES", "fake"), ("AWUI_FAKE_DELAY_MS", "0"), ("AWUI_HERDR", "0"),
        ("AWUI_MESH_SOCKET", target.socket().to_str().unwrap()),
    ]);
    let settings = awui_http::mesh_config::read_user_config(Some(&target.dir("config"))).unwrap();
    let server = awui_serve::serve(load_config(&env, settings.as_ref().map(|read| &read.config)).unwrap(), settings, env).await.unwrap();
    server.mesh_runtime().unwrap().refresh().await;
    assert!(target.socket().exists());

    fake_docker(&leader, &target, Worker::Forced);
    let added = peer(&leader, &["add", "lab", "--yes"]).await;
    assert_eq!(added.code, 0, "{}", added.err);
    let tested = peer(&leader, &["test", "lab"]).await;
    assert_eq!(tested.code, 0, "{}", tested.err);
    // The running service answered (its own mesh name), and no link fell back to in-process.
    assert!(tested.out.contains("harnesses: fake\n"), "{}", tested.out);
    assert!(!log_of(&target).contains(FALLBACK_NOTE), "{}", log_of(&target));
    assert_eq!(target.pins().snapshot().unwrap().inbound.into_values().next().unwrap().via, "forced");

    // --attach finds it too; a closed stdin ends the piped session cleanly.
    // The service's banner is relayed whole: the pipe drains until the service closes its end.
    let attached = peer(&target, &["serve-stdio", "--attach"]).await;
    assert_eq!((attached.code, attached.out.as_str(), attached.err.as_str()), (0, "AWUI-MESH/1 READY\n", ""));

    server.shutdown();
    tokio::time::timeout(Duration::from_secs(10), server).await.unwrap().unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn serve_stdio_exit_codes_without_a_service() {
    let target = Node::new("target");
    // Mesh off: 78 with the hint, before any socket is tried.
    let off = peer(&target, &["serve-stdio"]).await;
    assert_eq!((off.code, off.out.as_str(), off.err.as_str()), (78, "", "awui peer serve-stdio: the mesh is off on this node; set mesh.enabled: true in awui's config.yml\n"));
    target.worker_config();
    let mut forced_off = target.env();
    forced_off.push(("AWUI_MESH".into(), "0".into()));
    let zero = run(&forced_off, &["peer", "serve-stdio"], None).await;
    assert_eq!(zero.code, 78, "{}", zero.err);

    // No service: --attach is a temporary failure, the default falls back and says so.
    let attach = peer(&target, &["serve-stdio", "--attach"]).await;
    assert_eq!(attach.code, 75);
    assert!(attach.err.starts_with("awui peer serve-stdio: no running awui service to attach to ("), "{}", attach.err);
    let fallback = peer(&target, &["serve-stdio"]).await;
    assert_eq!((fallback.code, fallback.out.as_str(), fallback.err.as_str()), (0, "AWUI-MESH/1 READY\n", format!("{FALLBACK_NOTE}\n").as_str()));
    let ephemeral = peer(&target, &["serve-stdio", "--ephemeral"]).await;
    assert_eq!((ephemeral.code, ephemeral.out.as_str(), ephemeral.err.as_str()), (0, "AWUI-MESH/1 READY\n", ""));
    // Garbage on the wire is the link's error, not a clean end.
    let garbage = run(&target.env(), &["peer", "serve-stdio", "--ephemeral"], Some(b"not json\n")).await;
    assert_eq!(garbage.code, 1, "{}", garbage.err);
    let unknown = peer(&target, &["serve-stdio", "--policy", "nowhere", "--peer", "leader-box"]).await;
    assert_eq!((unknown.code, unknown.err.as_str()), (2, "awui peer serve-stdio: no mesh policy named \"nowhere\"\n"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_binary_routes_peer_with_usage_mesh_off_and_not_ported_exits() {
    let node = Node::new("cli");
    let bare = peer(&node, &[]).await;
    assert_eq!((bare.code, bare.out.as_str()), (2, ""));
    assert!(bare.err.starts_with("awui peer — the mesh's peer commands\n"));
    let help = peer(&node, &["--help"]).await;
    assert_eq!(help.code, 0);
    assert!(help.out.contains("Exit codes: 0 ok, 1 failed, 2 usage, 78 the mesh is off or config.yml is broken.\n"));
    let off = peer(&node, &["status"]).await;
    assert_eq!((off.code, off.out.as_str()), (0, "mesh: off\n  the mesh is off on this node; set mesh.enabled: true in awui's config.yml\n"));
    assert_eq!(peer(&node, &["add", "lab"]).await.code, 78);
    let deferred = peer(&node, &["invite"]).await;
    assert_eq!((deferred.code, deferred.err.as_str()), (1, "awui peer invite: not available in this build yet\n"));
    let bootstrap = peer(&node, &["bootstrap", "drishal@lab-box"]).await;
    assert_eq!(bootstrap.code, 0, "{}", bootstrap.err);
    // The node's HOME has no ~/.ssh key, so step 3 prints empty: it is the person's to do by hand.
    assert!(bootstrap.out.contains("# step 3 — bind an ssh key to the worker\n\n\n"), "{}", bootstrap.out);
    // Nothing above made state: off is honest, and usage reads nothing.
    assert!(!Path::new(&node.dir("state").join("mesh")).exists());
}
