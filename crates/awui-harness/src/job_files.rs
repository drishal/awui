//! A background job's own output file, read while it runs (`src/server/harness/job-files.ts`). Two kinds
//! of job write one: Claude Code's `run_in_background` Bash, whose result names the file, and `awui
//! jobwatch`, whose first line names its own. Neither reports on itself before it ends, so a chat looks
//! once a second and says how far the build or the test run has got, read by the tool rows' parser.
//!
//! The path comes from a tool's output, which a model can write: only a regular file of ours, named after
//! the job, in the folder that kind of job writes to, is opened, and never through a link.
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use crate::normalizer::reader::{ProgressRules, progress_by_rules};
use awui_view::output_facts::{TestProgress, test_progress};
use serde_json::{Value, json};

/// How long a job may print lines no parser here knows before a model is asked how to read them (Settings → Tool cards), and how many.
const LEARN_AFTER_MS: i64 = 15_000;
const LEARN_LINES: usize = 3;

/// One running job whose file is followed.
#[derive(Clone)]
pub struct Followed {
    pub path: PathBuf,
    /// The file as it was at the last look.
    pub stamp: String,
    pub since: i64,
    /// Its lines are read already, or a model was asked about them.
    pub asked: bool,
    pub rules: Option<ProgressRules>,
}

impl Followed {
    pub fn new(path: PathBuf, since: i64) -> Self { Self { path, stamp: String::new(), since, asked: false, rules: None } }

    /// Lay a model's rules over a look no parser here made anything of, and say whether it is time to ask for some.
    pub fn learned(&mut self, patch: &mut Value, now: i64) -> bool {
        if patch.get("widget").is_some() { self.asked = true; return false; }
        let Some(output) = patch["output"].as_str() else { return false };
        let due = !self.asked && now - self.since >= LEARN_AFTER_MS && output.split('\n').count() >= LEARN_LINES;
        if let Some(read) = self.rules.as_ref().and_then(|rules| progress_by_rules(rules, output)) { patch["widget"] = progress_widget(&read); }
        self.asked |= due;
        due
    }
}

/// Read at each end of a long file: the head says the total, the tail where it is.
const END_BYTES: u64 = 64 * 1024;

/// A jobwatch job's id, as its launcher prints it: `jw-` and eight hex digits.
pub fn is_jobwatch_id(id: &str) -> bool {
    id.strip_prefix("jw-").is_some_and(|hex| hex.len() == 8 && hex.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
}

/// What a job's progress says, as the widget every client already draws for omp's jobs.
pub fn progress_widget(p: &TestProgress) -> Value {
    let unit = p.unit.as_deref().unwrap_or("tests");
    let mut blocks = Vec::new();
    let failed = (p.failed > 0.0).then(|| json!({ "label": "failed", "text": p.failed.to_string(), "tone": "error" }));
    if p.total > 0.0 {
        let label = if unit == "%" { "Progress".to_string() } else { unit[..1].to_ascii_uppercase() + &unit[1..] };
        blocks.push(json!({ "kind": "meter", "label": label, "value": (p.done / p.total).min(1.0), "text": format!("{}{}", p.done, p.rest()), "tone": "success" }));
        if let Some(failed) = failed { blocks.push(json!({ "kind": "stat", "items": [failed] })); }
    } else {
        let mut items = vec![json!({ "label": unit, "text": p.done.to_string() })];
        items.extend(failed);
        blocks.push(json!({ "kind": "stat", "items": items }));
    }
    let mut widget = json!({ "blocks": blocks });
    if let Some(current) = p.current.as_deref().filter(|current| !current.is_empty()) {
        widget["stage"] = json!(current.chars().take(120).collect::<String>());
    }
    widget
}

#[cfg(unix)]
fn owner(info: &std::fs::Metadata) -> u32 {
    use std::os::unix::fs::MetadataExt;
    info.uid()
}

/// This user, as a file this process made is owned: `/proc/self` where there is one, else the home folder.
#[cfg(unix)]
fn me() -> Option<u32> {
    std::fs::metadata("/proc/self").ok().or_else(|| std::fs::metadata(std::env::var_os("HOME")?).ok()).map(|info| owner(&info))
}

/// The file a running job writes, from the words its call answered with; none when it names none to trust.
/// Windows has no owner to check and no jobwatch, so no file is followed there.
#[cfg(not(unix))]
pub fn job_file_of(_id: &str, _output: &str) -> Option<PathBuf> { None }

#[cfg(unix)]
pub fn job_file_of(id: &str, output: &str) -> Option<PathBuf> {
    if id.is_empty() || !id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')) { return None; }
    let path = if is_jobwatch_id(id) {
        output.lines().filter_map(|line| line.strip_prefix(&format!("jobwatch: {id} "))).find(|path| path.ends_with(&format!("/jobs/{id}.log")))?.to_string()
    } else {
        let end = format!("/tasks/{id}.output");
        let said = output.split("Output is being written to: ").nth(1)?.split_whitespace().next()?;
        let path = &said[..said.find(&end)? + end.len()];
        path.contains(&format!("/claude-{}/", me()?)).then(|| path.to_string())?
    };
    (path.starts_with('/') && !path.split('/').any(|part| part == "..")).then(|| PathBuf::from(path))
}

/// What a file said at one look: the fields to lay over the job's row.
#[derive(Debug)]
pub struct Reading {
    pub stamp: String,
    pub patch: Value,
}

fn gone(watched: bool) -> Option<Reading> { watched.then(|| Reading { stamp: "gone".into(), patch: json!({ "status": "stopped" }) }) }

/// How a jobwatch job stands, from the two small files its launcher leaves beside the log.
#[cfg(unix)]
fn watched_state(log: &Path) -> Value {
    let beside = |end: &str| std::fs::read_to_string(log.with_extension(end)).unwrap_or_default().trim().to_string();
    let ended = |text: &str| match text.parse::<i64>() {
        _ if text == "stopped" => Some(json!({ "status": "stopped" })),
        Ok(code) => Some(json!({ "status": if code == 0 { "done" } else { "failed" }, "exitCode": code })),
        Err(_) => None,
    };
    if let Some(said) = ended(&beside("exit")) { return said; }
    // No pid yet: the terminal is still opening.
    let Ok(pid) = beside("pid").parse::<u32>() else { return json!({}) };
    if crate::hermes::process_alive(pid) { return json!({}); }
    // Gone. Its last word may have landed since; without one it was killed, or the computer restarted.
    ended(&beside("exit")).unwrap_or_else(|| json!({ "status": "stopped" }))
}

#[cfg(not(unix))]
pub fn read_job_file(_id: &str, _path: &Path, _stamp: &str) -> Option<Reading> { None }

/// What a job's file says now; none when it cannot be read or is as it was at `stamp`.
#[cfg(unix)]
pub fn read_job_file(id: &str, path: &Path, stamp: &str) -> Option<Reading> {
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
    let watched = is_jobwatch_id(id);
    let me = me()?;
    let Some(dir) = path.parent().and_then(|dir| dir.canonicalize().ok()) else { return gone(watched) };
    if dir.file_name()? != if watched { "jobs" } else { "tasks" } { return None; }
    if !watched && !dir.to_string_lossy().contains(&format!("/claude-{me}/")) { return None; }
    if owner(&std::fs::metadata(&dir).ok()?) != me { return None; }
    let log = dir.join(path.file_name()?);
    // Regular files are checked for after opening, so opening must not wait on a pipe.
    const NONBLOCK: i32 = if cfg!(target_os = "macos") { 0x4 } else { 0o4000 };
    let Ok(mut file) = std::fs::OpenOptions::new().read(true).custom_flags(awui_core::platform::NO_FOLLOW | NONBLOCK).open(&log) else { return gone(watched) };
    let info = file.metadata().ok()?;
    if !info.is_file() || owner(&info) != me { return None; }
    let mut patch = if watched { watched_state(&log) } else { json!({}) };
    let now = format!("{}:{}.{}:{}", info.len(), info.mtime(), info.mtime_nsec(), patch["status"].as_str().unwrap_or(""));
    if now == stamp { return None; }
    let mut part = |from: u64| {
        let mut bytes = Vec::new();
        let _ = file.seek(SeekFrom::Start(from));
        let _ = (&mut file).take(END_BYTES).read_to_end(&mut bytes);
        String::from_utf8_lossy(&bytes).into_owned()
    };
    let raw = match info.len() {
        long if long > END_BYTES * 2 => format!("{}\n…[{} chars omitted]…\n{}", part(0), long - END_BYTES * 2, part(long - END_BYTES)),
        _ => part(0) + &part(END_BYTES),
    };
    // `script`, which records a jobwatch job's terminal, signs its log at both ends.
    let signed = |line: &str| watched && (line.starts_with("Script started on ") || line.starts_with("Script done on "));
    let text = raw.split('\n').map(|line| if signed(line) { "" } else { line }).collect::<Vec<_>>().join("\n");
    let shown = awui_view::output_facts::strip_ansi(&text).split('\n').map(|line| line.trim_end_matches('\r').rsplit('\r').next().unwrap_or("")).collect::<Vec<_>>().join("\n");
    if !shown.trim().is_empty() { patch["output"] = json!(crate::jobs::job_output(shown.trim())); }
    if let Some(progress) = test_progress(&text) { patch["widget"] = progress_widget(&progress); }
    Some(Reading { stamp: now, patch })
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("awui-job-files-{}-{}", std::process::id(), crate::chats::uuid_v4())).join(format!("claude-{}", me().unwrap())).join("p/s").join(name);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_claude_task_file_is_read_as_it_grows() {
        let file = folder("tasks").join("b1.output");
        std::fs::write(&file, "Running 4 tests using 1 worker\n[1/4] a.spec.ts › one\n").unwrap();
        let said = format!("Command running in background with ID: b1. Output is being written to: {}. You will be notified.", file.display());
        assert_eq!(job_file_of("b1", &said).as_deref(), Some(file.as_path()));
        let first = read_job_file("b1", &file, "").unwrap();
        assert_eq!(first.patch["widget"]["blocks"][0]["text"], "0/4 tests");
        assert!(read_job_file("b1", &file, &first.stamp).is_none(), "an unchanged file says nothing new");
        std::fs::write(&file, "Running 4 tests using 1 worker\n[1/4] a › one\n[2/4] a › two\n").unwrap();
        assert_eq!(read_job_file("b1", &file, &first.stamp).unwrap().patch["widget"]["blocks"][0]["text"], "1/4 tests");
    }

    #[test]
    fn lines_no_parser_knows_are_asked_about_once_and_read_by_the_answer() {
        let mut job = Followed::new(PathBuf::from("x"), 0);
        let look = || json!({ "output": "Linked 1 of 9 files\nLinked 2 of 9 files\nLinked 3 of 9 files" });
        assert!(!job.learned(&mut look(), 14_999), "too early");
        assert!(!job.learned(&mut json!({ "output": "one line" }), 20_000), "too little");
        assert!(job.learned(&mut look(), 15_000));
        assert!(!job.learned(&mut look(), 16_000), "once");
        job.rules = crate::normalizer::reader::read_rules(r#"{"unit":"files","rules":["Linked {done} of {total} files"]}"#, "Linked 1 of 9 files");
        let mut patch = look();
        job.learned(&mut patch, 17_000);
        assert_eq!(patch["widget"]["blocks"][0]["text"], "3/9 files");
        let mut known = Followed::new(PathBuf::from("x"), 0);
        known.learned(&mut json!({ "output": "a\nb\nc", "widget": {} }), 1);
        assert!(!known.learned(&mut look(), 90_000), "a job a parser reads is never asked about");
    }

    #[test]
    fn only_the_jobs_own_file_is_opened() {
        let dir = folder("tasks");
        std::fs::write(dir.join("secret"), "x").unwrap();
        std::os::unix::fs::symlink(dir.join("secret"), dir.join("b2.output")).unwrap();
        assert!(read_job_file("b2", &dir.join("b2.output"), "").is_none(), "never through a link");
        for path in ["/etc/passwd", "/tmp/claude-1/x/tasks/b2.output", "/tmp/tasks/b2.output"] {
            assert_eq!(job_file_of("b2", &format!("Output is being written to: {path}.")), None, "{path}");
        }
        assert_eq!(job_file_of("jw-0011aabb", "jobwatch: jw-0011aabb /home/x/../y/jobs/jw-0011aabb.log"), None);
    }

    #[test]
    fn a_watched_job_ends_as_its_exit_file_says() {
        let dir = folder("jobs");
        let log = dir.join("jw-0011aabb.log");
        std::fs::write(&log, "Script started on 2026-01-01 [x]\n   Compiling a v1\r    Building [=>  ] 3/7: a\rScript done on 2026").unwrap();
        std::fs::write(log.with_extension("pid"), std::process::id().to_string()).unwrap();
        let said = format!("jobwatch: jw-0011aabb {}\nmore", log.display());
        assert_eq!(job_file_of("jw-0011aabb", &said).as_deref(), Some(log.as_path()));
        let live = read_job_file("jw-0011aabb", &log, "").unwrap();
        assert_eq!((live.patch.get("status"), &live.patch["widget"]["blocks"][0]["text"]), (None, &json!("3/7 crates")));
        std::fs::write(log.with_extension("exit"), "101\n").unwrap();
        let end = read_job_file("jw-0011aabb", &log, &live.stamp).unwrap();
        assert_eq!((&end.patch["status"], &end.patch["exitCode"]), (&json!("failed"), &json!(101)));
        std::fs::remove_file(log.with_extension("exit")).unwrap();
        std::fs::write(log.with_extension("pid"), "999999999").unwrap();
        assert_eq!(read_job_file("jw-0011aabb", &log, "").unwrap().patch["status"], "stopped", "killed without a word");
        std::fs::remove_file(&log).unwrap();
        assert_eq!(read_job_file("jw-0011aabb", &log, "").unwrap().patch["status"], "stopped", "tidied away");
    }
}
