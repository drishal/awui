//! A scratch folder for a test, removed when the test's guard drops.
//!
//! Adapter tests spawn children in a real folder, so they need one; a folder named only by the
//! process id collides between tests running at once, and one that is never removed litters
//! `/tmp` on every run. This is both: unique per call, gone even when an assertion panics.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::{Value, json};

static NEXT: AtomicU64 = AtomicU64::new(1);

/// One test's own folder, deleted on drop.
pub struct Scratch {
    pub path: PathBuf,
}

impl Scratch {
    pub fn new(label: &str) -> Scratch {
        let path = std::env::temp_dir().join(format!(
            "awui-test-{label}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("a scratch folder is writable");
        Scratch { path }
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

pub async fn until(label: &str, done: impl Fn() -> bool) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(12);
    while !done() {
        assert!(std::time::Instant::now() < deadline, "{label} never came");
        tokio::time::sleep(std::time::Duration::from_millis(15)).await;
    }
}

/// Send "background please" to a scripted CLI, watch its command run on as a job, and wait until
/// the end was told (and, where the harness wakes its agent, answered).
pub async fn run_background_job(chat: &crate::chats::Chat, wakes: bool) {
    chat.send("background please");
    let until = async |label: &str, done: &dyn Fn(&[Value]) -> bool| {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(12);
        while !done(&chat.items()) {
            assert!(std::time::Instant::now() < deadline, "{label}: {:#?}", chat.items());
            tokio::time::sleep(std::time::Duration::from_millis(15)).await;
        }
    };
    until("a running job", &|items| items.iter().any(|item| item["jobs"][0]["status"] == "running" && item["jobs"][0]["startedAt"].is_number())).await;
    until("the job's end", &|items| {
        chat.status() == crate::chats::Status::Idle
            && items.iter().any(|item| item["title"] == "Background task")
            && (!wakes || items.iter().any(|item| item["kind"] == "assistant" && item["text"].as_str().is_some_and(|text| text.trim() == "NOTED")))
    }).await;
    expect_ended_job(&chat.items(), wakes);
}

/// What every harness's transcript holds once that command has ended, the same as the TypeScript
/// suite's `expectEndedJob`: the job settled on its call, and one line about it, never the text
/// the harness wrote for its agent.
pub fn expect_ended_job(items: &[Value], wakes: bool) {
    let of = |kind: &str| items.iter().filter(|item| item["kind"] == kind).collect::<Vec<_>>();
    assert_eq!(of("user").len(), 1, "{items:#?}");
    let call = of("tool")[0];
    assert_eq!(call["status"], "done");
    assert_eq!(call["jobs"].as_array().map(Vec::len), Some(1), "{call:#?}");
    let job = &call["jobs"][0];
    assert_eq!(
        [&job["kind"], &job["status"], &job["label"], &job["exitCode"], &job["output"]],
        [&json!("shell"), &json!("done"), &json!("sleep 1; echo finished"), &json!(0), &json!("finished")],
        "{job:#?}"
    );
    let notices = of("notice");
    assert_eq!(notices.len(), 1, "{notices:#?}");
    assert_eq!((&notices[0]["title"], &notices[0]["level"]), (&json!("Background task"), &json!("info")));
    let text = notices[0]["text"].as_str().unwrap_or_default();
    assert!(["sleep 1; echo finished", "Sleep then finish"].iter().any(|name| text == format!("Background command \"{name}\" completed (exit code 0)")), "{text}");
    assert_eq!(notices[0]["wakes"].as_bool().unwrap_or(false), wakes);
    let answers: Vec<&str> = of("assistant").iter().filter_map(|item| item["text"].as_str()).map(str::trim).filter(|text| !text.is_empty()).collect();
    assert_eq!(answers, if wakes { vec!["STARTED", "NOTED"] } else { vec!["STARTED"] });
    if wakes {
        let notice = items.iter().position(|item| item["kind"] == "notice");
        assert!(notice < items.iter().rposition(|item| item["kind"] == "assistant"), "the notice comes before the turn it started");
    }
}
