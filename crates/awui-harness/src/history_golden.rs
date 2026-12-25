//! A stored session read here must show the rows the reference server shows for it. The sessions and the reference's rows
//! are in `tests/fixtures/history/<harness>.json`, written by `tests/unit/history-golden.test.ts`; this side never
//! calls Node. A reopened chat and a live one come from different code, so a green live test says nothing about it.
use serde_json::Value;

/// A row's own id is each server's to make, and an absent field and a null one are the same to a page.
fn plain(value: &Value, top: bool) -> Value {
    match value {
        Value::Object(fields) => Value::Object(fields.iter().filter(|(key, value)| !value.is_null() && !(top && *key == "id")).map(|(key, value)| (key.clone(), plain(value, false))).collect()),
        Value::Array(rows) => Value::Array(rows.iter().map(|row| plain(row, false)).collect()),
        other => other.clone(),
    }
}

fn check(name: &str, read: impl Fn(&Value) -> Vec<Value>) {
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../../tests/fixtures/history/{name}.json"));
    let golden: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    let wanted = golden["items"].as_array().unwrap();
    let got = read(&golden["input"]);
    let mut wrong = Vec::new();
    for at in 0..wanted.len().max(got.len()) {
        let (want, have) = (wanted.get(at).map(|row| plain(row, true)).unwrap_or_default(), got.get(at).map(|row| plain(row, true)).unwrap_or_default());
        let keys = [&want, &have].iter().filter_map(|row| row.as_object()).flat_map(|row| row.keys().cloned()).collect::<std::collections::BTreeSet<_>>();
        for key in keys {
            if want.get(&key) != have.get(&key) {
                let show = |row: &Value| row.get(&key).map(|value| value.to_string().chars().take(300).collect::<String>());
                wrong.push(format!("row {at} ({}) {key}\n    reference {:?}\n    here      {:?}", want["kind"], show(&want), show(&have)));
            }
        }
    }
    assert!(wrong.is_empty(), "{name}'s stored session reads differently:\n{}", wrong.join("\n"));
}

#[test]
fn pi_history_reads_as_the_reference_reads_it() { check("pi", |input| crate::history::pi_items(input.as_str().unwrap())); }
#[test]
fn claude_history_reads_as_the_reference_reads_it() { check("claude", |input| crate::claude_sessions::session_items(input.as_str().unwrap())); }
/// What a reopened chat shows, then what is read apart from before the first and the last compaction.
fn compacted(input: &Value, first: i64, shown: fn(&std::path::Path) -> std::io::Result<Vec<Value>>, earlier: fn(&std::path::Path, Option<i64>) -> std::io::Result<Vec<Value>>) -> Vec<Value> {
    let file = std::env::temp_dir().join(format!("awui-compacted-{}.jsonl", rand::random::<u64>()));
    std::fs::write(&file, input.as_str().unwrap()).unwrap();
    let rows = [shown(&file).unwrap(), earlier(&file, Some(1_790_856_000_000 + first * 1000)).unwrap(), earlier(&file, None).unwrap()].concat();
    let _ = std::fs::remove_file(&file);
    rows
}
#[test]
fn a_compacted_pi_session_and_what_came_before_read_as_the_reference_reads_them() {
    check("pi-compacted", |input| compacted(input, 6, crate::history::pi_items_file, |file, at| crate::history::earlier_items_file(file, at, false)));
}
#[test]
fn a_compacted_claude_session_and_what_came_before_read_as_the_reference_reads_them() {
    check("claude-compacted", |input| compacted(input, 3, crate::claude_sessions::session_items_file, crate::claude_sessions::earlier_items_file));
}
#[test]
fn codex_history_reads_as_the_reference_reads_it() {
    check("codex", |input| crate::codex_transcript::items_to_chat_items(&crate::codex_transcript::rollout_items(&crate::codex_transcript::parse_rollout(input.as_str().unwrap()))));
}
#[test]
fn grok_history_reads_as_the_reference_reads_it() { check("grok", |input| crate::grok_transcript::items_from_folds(&crate::grok_transcript::folds_from_jsonl(input.as_str().unwrap()))); }
#[test]
fn dsh_history_reads_as_the_reference_reads_it() { check("dsh", |input| crate::dsh_transcript::items_from_events(&crate::dsh_transcript::events_from_text(input.as_str().unwrap()))); }
#[test]
fn opencode_history_reads_as_the_reference_reads_it() { check("opencode", |input| crate::opencode_messages::transcript_of(input.as_array().unwrap())); }
