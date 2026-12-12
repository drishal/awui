//! Hanging up what a terminal's shell started (`src/server/session-sweep.ts`).
//! A real terminal that closes sends SIGHUP to the shell and the job in front;
//! bash, zsh and fish pass it on to their background jobs (nohup'd and disowned
//! ones excepted), dash passes nothing. awui closes a terminal itself, so it
//! does the hang-up for the session: every process group the shell's session
//! still holds gets SIGHUP (and SIGCONT, for a stopped job), the shell's own
//! group first. Every group gets it, so `disown` alone does not save a job; one
//! that ignores SIGHUP itself (nohup, disown -h) lives on. Nothing here ever
//! kills: SIGKILL stays in `terminal.rs` and only for the shell's own group,
//! because whatever is still alive in another group after a SIGHUP ignores it
//! on purpose. A program that leaves the session on its own (setsid, a daemon,
//! tmux) is not in it and is untouched.
//!
//! Why a session and not the process tree: the shell is the session leader
//! (portable-pty's Unix spawn calls setsid, as forkpty does), so its pid is the
//! session id for as long as any member lives, even after the shell itself has
//! gone, and the kernel never reuses a number that is still some process's
//! session or group id. Once the session is empty the number is free, so on
//! Linux the caller also records the shell's start time and nothing is
//! signalled if a process with that pid started at another time. macOS has no
//! such check, and an exited shell is not swept there (no tty to name its
//! session). Everything is best effort and silent: a listing or a signal that
//! fails is ignored, and nothing about a user's processes is logged.

use std::io::Read;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// USER_HZ: the unit of /proc's start times, 100 on every mainstream Linux.
const CLOCK_TICKS: i64 = 100;
/// A `ps` listing is bounded in wall time and bytes; a wedged one is killed.
const PS_TIMEOUT: Duration = Duration::from_secs(3);
const PS_MAX_BYTES: usize = 1024 * 1024;

/// What a sweep may know about the shell it is clearing up after.
#[derive(Debug, Clone, Default)]
pub struct SweepOptions {
    /// The shell's controlling terminal (macOS: `ttys003`), where there is no
    /// /proc to read a session id from; read while the shell is alive.
    pub tty: Option<String>,
    /// For a terminal whose shell has already exited, when it did (epoch ms).
    /// A group is only hung up if one of its members was already running by
    /// then, so a stranger that has since been given the shell's old pid as a
    /// new session is left alone.
    pub exited_at: Option<i64>,
    /// The shell's start time as /proc counts it, read when the terminal was
    /// created. Linux only. If a process with the shell's pid exists and
    /// started at another time, that pid is a stranger's and nothing is
    /// signalled.
    pub start_ticks: Option<String>,
}

#[derive(Debug, Clone, Copy)]
struct Stat {
    pgid: i32,
    session: i32,
    start_ticks: Option<i64>,
}

/// One process's group, session, start time and tty, from one listing.
#[derive(Debug, Clone)]
struct Proc {
    pid: i32,
    pgid: i32,
    session: i32,
    /// When the process started (epoch ms); only Linux knows.
    started_at: Option<i64>,
    tty: Option<String>,
}

/// The groups of the shell's session as found by one scan, the shell's own first.
#[derive(Debug, Clone)]
struct Group {
    pgid: i32,
    pids: Vec<i32>,
}

/// `/proc/<pid>/stat` split after the LAST ")": the name may hold spaces and
/// parentheses, so every field before it is unreliable.
fn parse_stat(text: &str) -> Option<Stat> {
    let close = text.rfind(')')?;
    let rest = text.get(close + 2..)?;
    let fields: Vec<&str> = rest.split(' ').collect();
    Some(Stat {
        pgid: fields.get(2)?.parse().ok()?,
        session: fields.get(3)?.parse().ok()?,
        start_ticks: fields.get(19)?.parse::<i64>().ok(),
    })
}

/// The stat line as text. A process name is arbitrary bytes on Linux, so a
/// listing must not be lost to one name that is not UTF-8; only the fields
/// after the last ")" are read, and a replacement character cannot shift them.
fn stat_text(pid: u32) -> Option<String> {
    let bytes = std::fs::read(format!("/proc/{pid}/stat")).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

fn stat_of(pid: u32) -> Option<Stat> {
    parse_stat(&stat_text(pid)?)
}

/// When a live process started, as the raw tick count in `/proc/<pid>/stat`
/// (field 22): an exact identity for a pid, with no boot-time arithmetic.
/// Undefined where there is no /proc, or the process is gone.
pub fn start_ticks_of(pid: u32) -> Option<String> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    let text = stat_text(pid)?;
    let close = text.rfind(')')?;
    text.get(close + 2..)?.split(' ').nth(19).map(str::to_string)
}

fn linux_procs() -> Vec<Proc> {
    if !cfg!(target_os = "linux") {
        return Vec::new();
    }
    let boot = std::fs::read_to_string("/proc/stat")
        .ok()
        .and_then(|stat| {
            stat.lines()
                .find_map(|line| line.strip_prefix("btime "))
                .and_then(|value| value.trim().parse::<i64>().ok())
        })
        .map(|seconds| seconds * 1000)
        .unwrap_or(0);
    let Ok(entries) = std::fs::read_dir("/proc") else {
        // A listing that fails is an empty session, not a crash.
        return Vec::new();
    };
    let mut procs = Vec::new();
    for entry in entries.flatten() {
        let Some(pid) = entry.file_name().to_str().and_then(|name| name.parse::<i32>().ok()) else {
            continue;
        };
        // Gone while listing, or unreadable with no permission to look: skip it.
        let Some(stat) = stat_of(pid as u32) else {
            continue;
        };
        let started_at = if boot > 0 {
            stat.start_ticks
                .map(|ticks| boot + (ticks / CLOCK_TICKS) * 1000)
        } else {
            None
        };
        procs.push(Proc { pid, pgid: stat.pgid, session: stat.session, started_at, tty: None });
    }
    procs
}

/// One bounded `ps` run. A listing or a `ps` that cannot be started is empty.
fn run_bounded(program: &str, args: &[&str]) -> Option<String> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut stdout = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut kept = Vec::new();
        let mut buffer = [0u8; 8192];
        loop {
            match stdout.read(&mut buffer) {
                Ok(0) => break,
                Ok(read) => {
                    let room = PS_MAX_BYTES.saturating_sub(kept.len());
                    kept.extend_from_slice(&buffer[..read.min(room)]);
                    if kept.len() >= PS_MAX_BYTES {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
        kept
    });
    let deadline = Instant::now() + PS_TIMEOUT;
    let mut succeeded = false;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                succeeded = status.success();
                break;
            }
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(10)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break;
            }
        }
    }
    let bytes = reader.join().ok()?;
    if !succeeded {
        return None;
    }
    String::from_utf8(bytes).ok()
}

fn ps_procs() -> Vec<Proc> {
    let Some(output) = run_bounded("ps", &["-A", "-o", "pid=,pgid=,tty="]) else {
        return Vec::new();
    };
    output
        .lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let pid = fields.next()?.parse().ok()?;
            let pgid = fields.next()?.parse().ok()?;
            let tty = fields.next()?;
            Some(Proc { pid, pgid, session: 0, started_at: None, tty: Some(tty.to_string()) })
        })
        .collect()
}

/// The controlling terminal of a LIVE process (macOS: where `ps` has no
/// session id), or None (none, not asked, or the process is gone).
pub fn tty_of(pid: u32) -> Option<String> {
    if cfg!(target_os = "linux") || cfg!(windows) || pid <= 1 {
        return None;
    }
    let output = run_bounded("ps", &["-o", "tty=", "-p", &pid.to_string()])?;
    let tty = output.trim();
    (!tty.is_empty() && !tty.starts_with('?')).then(|| tty.to_string())
}

fn scan_session(shell_pid: u32, options: &SweepOptions) -> Vec<Group> {
    let linux = cfg!(target_os = "linux");
    if !linux && options.tty.is_none() {
        return Vec::new();
    }
    if shell_pid <= 1 {
        return Vec::new();
    }
    let procs = if linux { linux_procs() } else { ps_procs() };
    let me = procs.iter().find(|proc| proc.pid == std::process::id() as i32);
    let mine = me.map(|proc| proc.pgid);
    // Never the server's own session (or terminal), and never init's: a shell
    // that is not the leader of a session of its own is not one this can speak for.
    if let Some(me) = me {
        if linux {
            if me.session == shell_pid as i32 {
                return Vec::new();
            }
        } else if options.tty.as_deref().is_some_and(|tty| me.tty.as_deref() == Some(tty)) {
            return Vec::new();
        }
    }
    // A process that has the shell's pid now but started at another time is a
    // stranger's: the old session is empty and its number was reused. (No
    // process at that pid is the normal case of an exited shell whose jobs
    // still hold the session.)
    if linux && let Some(expected) = options.start_ticks.as_deref()
        && let Some(now) = start_ticks_of(shell_pid)
        && now != expected
    {
        return Vec::new();
    }
    let members = procs.iter().filter(|proc| {
        if linux {
            proc.session == shell_pid as i32
        } else {
            options.tty.as_deref().is_some_and(|tty| proc.tty.as_deref() == Some(tty))
        }
    });
    let mut groups: std::collections::BTreeMap<i32, Vec<&Proc>> = std::collections::BTreeMap::new();
    let self_pid = std::process::id() as i32;
    for proc in members {
        if proc.pgid <= 1 || Some(proc.pgid) == mine || proc.pgid == self_pid || proc.pid == self_pid {
            continue;
        }
        groups.entry(proc.pgid).or_default().push(proc);
    }
    let mut wanted: Vec<Group> = groups
        .into_iter()
        .filter(|(_, list)| {
            if linux && let Some(exited_at) = options.exited_at {
                // The shell is gone: only a group with a member that was already
                // running when it went belongs to it. A start time computed from
                // the truncated boot time is never later than the real one, and
                // exited_at is never earlier than the real exit.
                list.iter().any(|proc| proc.started_at.is_some_and(|started| started <= exited_at))
            } else {
                true
            }
        })
        .map(|(pgid, list)| Group { pgid, pids: list.iter().map(|proc| proc.pid).collect() })
        .collect();
    let shell_group = procs
        .iter()
        .find(|proc| proc.pid == shell_pid as i32)
        .map_or(shell_pid as i32, |proc| proc.pgid);
    wanted.sort_by_key(|group| (group.pgid != shell_group, group.pgid));
    wanted
}

/// The process groups of the shell's session, the shell's own first, never the
/// server's own group or init's. Empty when the session cannot be told (no
/// /proc, no tty) or has nothing left.
pub fn session_groups(shell_pid: u32, options: &SweepOptions) -> Vec<u32> {
    scan_session(shell_pid, options).into_iter().map(|group| group.pgid as u32).collect()
}

/// Whether a group found by a scan is still a group of this session, from its
/// own members only (no new scan of the whole process table).
fn still_in_session(group: &Group, shell_pid: u32, options: &SweepOptions) -> bool {
    if cfg!(target_os = "linux") {
        return group.pids.iter().any(|pid| {
            stat_of(*pid as u32)
                .is_some_and(|stat| stat.session == shell_pid as i32 && stat.pgid == group.pgid)
        });
    }
    let list = group.pids.iter().map(i32::to_string).collect::<Vec<_>>().join(",");
    let Some(output) = run_bounded("ps", &["-o", "pid=,pgid=,tty=", "-p", &list]) else {
        return false;
    };
    output.lines().any(|line| {
        let mut fields = line.split_whitespace();
        let _pid = fields.next();
        matches!(
            (fields.next().and_then(|pgid| pgid.parse::<i32>().ok()), fields.next(), options.tty.as_deref()),
            (Some(pgid), Some(tty), Some(wanted)) if pgid == group.pgid && tty == wanted
        )
    })
}

#[cfg(unix)]
fn signal_group(pgid: i32, signal: i32) {
    if pgid <= 1 {
        return;
    }
    unsafe {
        libc::kill(-pgid, signal);
    }
}

/// SIGHUP then SIGCONT to every group of the shell's session (see the file's
/// header). Never throws, never kills, and never signals the server's group.
#[cfg(unix)]
pub fn hang_up_session(shell_pid: u32, options: &SweepOptions) {
    for group in scan_session(shell_pid, options) {
        // The scan and the signal are not one step: look at the group's own
        // members again just before, so a group that has since ended (and
        // whose number could be reused) is not signalled.
        if !still_in_session(&group, shell_pid, options) {
            continue;
        }
        signal_group(group.pgid, libc::SIGHUP);
        signal_group(group.pgid, libc::SIGCONT);
    }
}

/// Sessions and signals are a Unix idea; Windows closes the ConPTY tree itself.
#[cfg(not(unix))]
pub fn hang_up_session(_shell_pid: u32, _options: &SweepOptions) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stat_parsing_follows_the_last_paren() {
        // "pid (comm) state ppid pgrp session tty_nr ... starttime"; the name
        // holds both a space and parentheses, which must not shift the fields.
        let text = "4321 (a) b (c) S 1 4321 4321 0 0 0 0 0 0 0 0 0 0 0 20 0 1 0 987";
        let stat = parse_stat(text).expect("a complete stat line");
        assert_eq!((stat.pgid, stat.session, stat.start_ticks), (4321, 4321, Some(987)));
    }

    #[test]
    fn a_truncated_stat_is_none() {
        assert!(parse_stat("12 (x) S 1").is_none());
        assert!(parse_stat("no fields at all").is_none());
    }
}
