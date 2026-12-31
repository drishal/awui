//! `awui update [edge | version]`: the installed awui becomes a published release, or CI's build of the latest commit, and the desktop client with it when there is
//! one. It is also the way from a checkout's build to a release: `setup.sh` leaves links into the checkout, and this puts
//! the released files in their place (`./setup.sh --update` links them back). Everything is downloaded, checked against its
//! published SHA-256 and started once before anything installed is touched.
//!
//! `awui install desktop` (desktop.rs) fetches its one file through the same functions.
use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use awui_core::config::Env;
use sha2::{Digest, Sha256};

use crate::service::{UNIT_NAME, run_manager};
use crate::system::SystemctlRunner;

/// Where the releases are; `AWUI_RELEASES_URL` names another copy laid out the same way (a mirror, a folder as
/// `file://`), with GitHub's list of them beside the version folders as `releases.json`.
const RELEASES: &str = "https://github.com/drishal/awui/releases/download";
const RELEASE_LIST: &str = "https://api.github.com/repos/drishal/awui/releases?per_page=100";
/// The first release whose files this command knows; the ones before it were another program.
const FIRST: [u64; 3] = [0, 1, 0];
/// The one pre-release CI keeps on the newest commit that passed (.github/workflows/ci.yml). Its files carry a version
/// like `0.1.0-edge.g0f5d9a051`, which is also its title, and the next commit's take their place.
const EDGE: &str = "edge";
/// A download may not fill a disk: today the largest is about 50 MB.
const MAX_PACKED: u64 = 256 << 20;

/// One file of a release, by curl, which knows this computer's proxy and certificates and draws its own progress.
fn download(url: &str, to: &Path, progress: bool) -> Result<(), String> {
    let mut command = awui_core::process::command("curl", &[]);
    command.args(["-fL", "--proto", "=https,file", "--proto-redir", "=https", "--max-redirs", "5", "--connect-timeout", "20", "--speed-limit", "1000", "--speed-time", "60"])
        .args(["--max-filesize", &MAX_PACKED.to_string(), if progress { "--progress-bar" } else { "-sS" }, "-o"]).arg(to).args(["--", url])
        .stdin(Stdio::null());
    // The progress bar is drawn on stderr, so only the quiet request's words can be kept for the error.
    if progress { command.stderr(Stdio::inherit()); }
    let output = command.output().map_err(|error| format!("cannot run curl, which does the downloading: {error}"))?;
    if output.status.success() { return Ok(()) }
    let said = String::from_utf8_lossy(&output.stderr);
    Err(format!("cannot download {url}{}{}", if said.trim().is_empty() { "" } else { ": " }, said.trim()))
}

/// The folder a download is unpacked and tried in: beside where it will be installed, so that placing it is one rename.
pub(crate) struct Staging(pub PathBuf);

impl Staging {
    pub(crate) fn new(bin: &Path) -> Result<Self, String> {
        let dir = bin.join(format!(".awui-update.{}", std::process::id()));
        crate::service::create_private_dir(&dir)?;
        Ok(Self(dir))
    }
}

impl Drop for Staging {
    fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
}

/// `name` from a release, once it matches the SHA-256 published beside it. `missing` is what to say when it is not there.
pub(crate) fn fetch(env: &Env, version: &str, name: &str, missing: &str, dir: &Path, out: &mut dyn Write) -> Result<PathBuf, String> {
    let base = env.non_empty("AWUI_RELEASES_URL").unwrap_or(RELEASES).trim_end_matches('/');
    let (url, missing) = if is_edge(version) { (format!("{base}/{EDGE}/{name}"), "a newer build may have taken its place; `awui update edge` installs that one") } else { (format!("{base}/v{version}/{name}"), missing) };
    let (sum, packed) = (dir.join("sha256"), dir.join(name));
    // The small file first: a version without this file is told before anything big is fetched.
    download(&format!("{url}.sha256"), &sum, false).map_err(|error| format!("{error}\n{missing}"))?;
    // curl draws its bar itself, so the line above it has to be out first.
    writeln!(out, "downloading {name}").and_then(|()| out.flush()).map_err(|error| error.to_string())?;
    download(&url, &packed, true)?;
    let bytes = std::fs::read(&packed).map_err(|error| format!("cannot read the download: {error}"))?;
    let expected = std::fs::read_to_string(&sum).map_err(|error| format!("cannot read the checksum: {error}"))?;
    let actual: String = Sha256::digest(&bytes).iter().map(|byte| format!("{byte:02x}")).collect();
    if expected.split_whitespace().next() == Some(actual.as_str()) { return Ok(packed) }
    Err("the download does not match its published checksum, so nothing was installed; try again".into())
}

/// Prove a downloaded program starts here before it takes the installed one's place: `awui desktop` and systemd start
/// theirs with nowhere to print, so a missing system library is only ever told here.
pub(crate) fn try_out(program: &Path, name: &str, version: &str) -> Result<(), String> {
    let output = Command::new(program).arg("--version").stdin(Stdio::null()).output().map_err(|error| format!("{name} {version} does not run on this computer, so nothing was installed: {error}"))?;
    if output.status.success() && String::from_utf8_lossy(&output.stdout).trim() == version { return Ok(()) }
    Err(format!("{name} {version} does not run on this computer, so nothing was installed: {}", String::from_utf8_lossy(&output.stderr).trim()))
}

pub(crate) fn place(from: &Path, to: &Path) -> Result<(), String> {
    std::fs::rename(from, to).map_err(|error| format!("cannot install {}: {error}", to.display()))
}

/// A launcher someone wrote themselves, which no command here replaces: ours are links or many megabytes.
fn is_script(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_file() && metadata.len() < 1 << 20)
}

/// `1.2.3` or `1.2.3-rc.1` as its numbers and whether it is a test release. The text goes into a URL and a file name, so
/// nothing else passes.
fn numbers(version: &str) -> Option<([u64; 3], bool)> {
    let (base, suffix) = version.split_once('-').map_or((version, None), |(base, suffix)| (base, Some(suffix)));
    if suffix.is_some_and(|suffix| suffix.is_empty() || !suffix.chars().all(|c| c.is_ascii_alphanumeric() || c == '.')) { return None }
    let parts: Vec<u64> = base.split('.').map(|part| part.bytes().all(|c| c.is_ascii_digit()).then(|| part.parse().ok())?).collect::<Option<_>>()?;
    Some((parts.try_into().ok()?, suffix.is_some()))
}

fn is_edge(version: &str) -> bool { version.contains("-edge.") }

/// The version of the latest commit's build, from the title of the release that holds it.
fn edge(list: &str) -> Option<String> {
    let releases: Vec<serde_json::Value> = serde_json::from_str(list).ok()?;
    let title = releases.iter().find(|release| release["tag_name"] == EDGE)?["name"].as_str()?;
    (is_edge(title) && numbers(title).is_some()).then(|| title.to_string())
}

/// The newest release that is not a test one, by its number: GitHub's own "latest" skips every release marked pre-release,
/// which awui's have been.
fn newest(list: &str) -> Option<String> {
    let releases: Vec<serde_json::Value> = serde_json::from_str(list).ok()?;
    releases.iter().filter(|release| release["draft"] != true).filter_map(|release| release["tag_name"].as_str()?.strip_prefix('v'))
        .filter_map(|version| match numbers(version) { Some((number, false)) if number >= FIRST => Some((number, version)), _ => None })
        .max().map(|(_, version)| version.to_string())
}

/// The version an installed copy answers with; a link into a checkout has none that says which commit it is.
fn copied_version(path: &Path) -> Option<String> {
    if !std::fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_file()) { return None }
    let output = Command::new(path).arg("--version").stdin(Stdio::null()).output().ok()?;
    output.status.success().then(|| String::from_utf8_lossy(&output.stdout).trim().to_string())
}

/// Whether to restart a running service once the files are in place, asked before the download so nobody has to wait for
/// the question. Without a terminal to ask on, it restarts only when that is known to stop no chat.
fn wants_restart(env: &Env, out: &mut dyn Write) -> bool {
    let live = crate::headless::find_server(env).ok().and_then(|(_, client)| client.sessions().ok()).map(|overview| crate::headless::live_chats(&overview).len());
    if !std::io::stdin().is_terminal() { return live == Some(0) }
    let _ = out.flush();
    match live {
        Some(0) => crate::mcp_setup::prompt("Restart the awui service once the update is ready?", true),
        Some(live) => crate::mcp_setup::prompt(&format!("The awui service has {live} live chat{}; restart it once the update is ready (this stops them)?", if live == 1 { "" } else { "s" }), false),
        None => crate::mcp_setup::prompt("The awui service may have live chats; restart it once the update is ready (this stops them)?", false),
    }
}

fn update(env: &Env, wanted: Option<&str>, systemctl: &impl SystemctlRunner, out: &mut dyn Write) -> Result<(), String> {
    let bin = crate::service::default_bin_dir(env)?;
    let (awui, rune) = (bin.join("awui"), bin.join("awui-rune"));
    if awui.symlink_metadata().is_err() {
        return Err(format!("there is no {} to update; `install service` puts awui there, and a package from elsewhere is updated the way it was installed", awui.display()))
    }
    if is_script(&awui) { return Err(format!("{} is a script someone wrote, so it was left alone", awui.display())) }
    let has_rune = rune.symlink_metadata().is_ok() && !is_script(&rune);

    let staging = Staging::new(&bin)?;
    let dir = &staging.0;
    let version = match wanted {
        Some(version) if version != EDGE => version.to_string(),
        _ => {
            let list = dir.join("releases.json");
            let url = env.non_empty("AWUI_RELEASES_URL").map_or_else(|| RELEASE_LIST.to_string(), |url| format!("{}/releases.json", url.trim_end_matches('/')));
            download(&url, &list, false)?;
            let list = std::fs::read_to_string(&list).map_err(|error| format!("cannot read the list of releases: {error}"))?;
            if wanted.is_some() { edge(&list).ok_or("no build of the latest commit is published yet")? } else { newest(&list).ok_or("no release of awui 0.1.0 or later is published yet")? }
        }
    };
    let before = copied_version(&awui);
    // A version given by its number is always fetched: that is how a damaged copy is replaced by itself.
    if wanted.is_none_or(|wanted| wanted == EDGE) && before.as_ref() == Some(&version) && (!has_rune || copied_version(&rune).as_ref() == Some(&version)) {
        return writeln!(out, "awui {version} is the latest {}, and it is installed", if wanted.is_some() { "build" } else { "release" }).map_err(|error| error.to_string())
    }
    let running = systemctl.run(&["--user", "is-active", "--quiet", UNIT_NAME]).is_ok_and(|output| output.status.success());
    let restart = running && wants_restart(env, out);

    let target = format!("{}-unknown-linux-gnu", std::env::consts::ARCH);
    let missing = format!("awui {version} may have no package for this computer; ./setup.sh --update in a checkout builds the latest commits");
    let packed = fetch(env, &version, &format!("awui-serve-{version}-{target}.tar.gz"), &missing, dir, out)?;
    let output = Command::new("tar").arg("-xzf").arg(&packed).arg("-C").arg(dir).args(["./awui-serve", "./awui-tui"]).stdin(Stdio::null()).output().map_err(|error| format!("cannot run tar, which unpacks the download: {error}"))?;
    if !output.status.success() { return Err(format!("cannot unpack the download: {}", String::from_utf8_lossy(&output.stderr).trim())) }
    try_out(&dir.join("awui-serve"), "awui", &version)?;
    let client = if has_rune { Some(crate::desktop::fetch(env, &version, dir, out)?) } else { None };

    let checkout = std::fs::read_link(&awui).ok();
    place(&dir.join("awui-tui"), &bin.join("awui-tui"))?;
    if let Some(client) = &client { place(client, &rune)?; }
    place(&dir.join("awui-serve"), &awui)?;
    let mut say = |line: String| writeln!(out, "{line}").map_err(|error| error.to_string());
    say(format!("awui {version} installed at {}{}", awui.display(), if client.is_some() { ", with its desktop client" } else { "" }))?;
    if !has_rune && rune.exists() { say(format!("{} is a script someone wrote, so the desktop client was left alone", rune.display()))?; }
    match (checkout, before) {
        (Some(build), _) => say(format!("it takes the place of the link to {}; ./setup.sh --update in that checkout goes back to its build", build.display()))?,
        (None, Some(before)) if before != version && numbers(&before).is_some_and(|(number, _)| number >= FIRST) => say(format!("`awui update {}` goes back", if is_edge(&before) { EDGE } else { &before }))?,
        _ => {}
    }
    if restart {
        run_manager(systemctl, &["--user", "restart", UNIT_NAME])?;
        return say("the awui service was restarted".into())
    }
    say(if running { "the awui service still runs the version from before: `systemctl --user restart awui` once your chats are done".into() } else { "an awui that is running now keeps its version until it is started again".into() })
}

pub(crate) fn run(args: &[String], env: &Env, options: &crate::CliOptions, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    const HELP: &str = "awui update [edge | version]\n\nReplace the awui in ~/.local/bin, and awui-rune beside it, with the latest release, with the build of the\nlatest commit (edge), or with the version named. A link into a checkout is replaced too; ./setup.sh --update\nthere goes back to its build.\nIt asks before it restarts a running service.";
    if args.iter().any(|arg| matches!(arg.as_str(), "--help" | "-h")) { return writeln!(out, "{HELP}").map_or(1, |()| 0) }
    let wanted = args.first().map(|version| version.trim_start_matches('v'));
    if args.len() > 1 || wanted.is_some_and(|version| version != EDGE && numbers(version).is_none()) {
        crate::write_error(err, format!("update: expected nothing, `edge`, or one version like 0.1.0\n\n{HELP}"));
        return 64
    }
    let result = if std::env::consts::OS != "linux" { Err("updating in place is supported on Linux only; take the new package from the releases page".into()) }
        else if wanted.and_then(numbers).is_some_and(|(number, _)| number < FIRST) { Err("0.1.0 is the first version this command can install".into()) }
        else { update(env, wanted, &crate::system::ProcessSystemctl::new(options.systemctl.as_deref()), out) };
    match result {
        Ok(()) => 0,
        Err(error) => { crate::write_error(err, format!("update: {error}")); 1 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_newest_release_is_the_highest_number_that_is_not_a_test_or_a_draft() {
        let list = |tags: &[&str]| serde_json::to_string(&tags.iter().map(|tag| serde_json::json!({"tag_name": tag, "draft": *tag == "v9.0.0", "prerelease": true})).collect::<Vec<_>>()).unwrap();
        assert_eq!(newest(&list(&["v0.2.0", "v0.10.0", "v0.9.1", "v0.11.0-rc.1", "v9.0.0", "nightly"])).as_deref(), Some("0.10.0"));
        assert_eq!(newest(&list(&["v0.0.3-beta.1", "v0.0.4"])), None);
        assert_eq!(newest("{\"message\":\"rate limited\"}"), None);
        for bad in ["", "1.2", "1.2.3.4", "1.2.x", "1.2.3-", "1.2.3-../x", "../1.2.3"] { assert_eq!(numbers(bad), None, "{bad}"); }
    }
}
