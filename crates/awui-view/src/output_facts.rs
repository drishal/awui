//! Facts read from a tool call's output: test tallies, compiler errors, search hits, git changes,
//! packages installed, and JSON-array sizes. Each parser claims an output only for its recognized shape.
//! Candidate values retain the line they came from for a later decision. `testProgress` reads the
//! partial output as well. This is `src/shared/output-facts.ts`, ported; no row wording lives here.

use crate::turns::ToolItem;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

const MAX_LINES: usize = 600;
const MAX_ROWS: usize = 50;
const EVIDENCE_MAX: usize = 120;

/// One structured line of a richer body: a search hit, a compiler error, a changed file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FactRow {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<f64>,
    pub text: String,
}

/// One value a parser read, with its bounded evidence. Values remain data, never a decision.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolCandidate {
    pub key: String,
    pub value: Value,
    pub source: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub evidence: Option<String>,
}

/// What a settled output says, without interpreting unclaimed text.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct ToolFacts {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    pub facts: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failed: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rows: Option<Vec<FactRow>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub candidates: Option<Vec<ToolCandidate>>,
}

/// How far a running command has got: tests, or what `unit` names.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TestProgress {
    pub done: f64,
    /// 0 when the tool never announces one (node:test, Bun, a piped Vitest or cargo): a count, not a bar.
    pub total: f64,
    pub failed: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current: Option<String>,
    /// What is counted when it is not tests: "files", "crates", "builds", "paths", "steps", or "%".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
}

impl TestProgress {
    /// What follows the bold count: "/27 tests", " files" with no total, or "%" (`progressRest`).
    pub fn rest(&self) -> String {
        let unit = self.unit.as_deref().unwrap_or("tests");
        if unit == "%" { return "%".into(); }
        if self.total > 0.0 { return format!("/{} {unit}", number(self.total)); }
        format!(" {}", if self.done == 1.0 { unit.strip_suffix('s').unwrap_or(unit) } else { unit })
    }
}

type Args = Map<String, Value>;

/// A call's arguments as an object; empty when they do not parse or contain another JSON type.
pub fn tool_args(raw: &str) -> Args {
    serde_json::from_str::<Value>(raw).ok().and_then(|value| value.as_object().cloned()).unwrap_or_default()
}

fn none() -> ToolFacts { ToolFacts::default() }
fn number(n: f64) -> String { crate::words::js_number_to_string(n) }
fn plural(n: f64, word: &str) -> String { format!("{} {}{}", number(n), word, if n == 1.0 { "" } else { "s" }) }
pub(crate) fn cut(text: &str, max: usize) -> String {
    let text = crate::strings::trim_js(text);
    if crate::strings::utf16_len(text) > max { format!("{}…", crate::strings::utf16_slice(text, 0, max - 1)) } else { text.into() }
}

pub(crate) fn digits_after(text: &str) -> usize {
    let mut count = 0;
    for byte in text.as_bytes() {
        if !byte.is_ascii_digit() { break; }
        count += 1;
    }
    count
}
/// JavaScript's `(\d+) word\b`: the first adjacent number and complete ASCII word.
fn count(line: &str, word: &str) -> f64 {
    let word = word.strip_suffix('?').unwrap_or(word);
    let mut from = 0;
    while let Some(relative) = line[from..].find(word) {
        let at = from + relative;
        let after = at + word.len();
        if matches!(line[after..].chars().next(), Some(c) if c.is_ascii_alphanumeric() || c == '_') { from = after; continue; }
        if at >= 2 && line.as_bytes()[at - 1] == b' ' {
            let mut first = at - 1;
            while first.checked_sub(1).is_some_and(|at| line.as_bytes()[at].is_ascii_digit()) { first -= 1; }
            if first < at.saturating_sub(1) {
                if let Ok(n) = line[first..at - 1].parse::<f64>() { return n; }
            }
        }
        from = after;
    }
    0.0
}

fn tally(passed: f64, failed: f64, skipped: f64) -> Vec<String> {
    let mut facts = Vec::new();
    if passed > 0.0 { facts.push(format!("{} passed", number(passed))); }
    if failed > 0.0 { facts.push(format!("{} failed", number(failed))); }
    if skipped > 0.0 { facts.push(format!("{} skipped", number(skipped))); }
    facts
}
fn candidate(key: &str, value: Value, evidence: Option<&str>) -> ToolCandidate {
    ToolCandidate { key: key.into(), value, source: "sniffer".into(), evidence: evidence.filter(|e| !e.is_empty()).map(|e| cut(e, EVIDENCE_MAX)) }
}
fn num_candidate(key: &str, n: f64, line: Option<&str>) -> ToolCandidate { candidate(key, serde_json::Number::from_f64(n).map_or(Value::Null, Value::Number), line) }
fn finish(facts: ToolFacts, candidates: Vec<ToolCandidate>) -> ToolFacts { ToolFacts { candidates: (!candidates.is_empty()).then_some(candidates), ..facts } }

pub fn strip_ansi(text: &str) -> std::borrow::Cow<'_, str> {
    if !text.contains('\u{1b}') { return text.into(); }
    let bytes = text.as_bytes();
    let mut out = String::new();
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == 0x1b && bytes.get(at + 1) == Some(&b'[') {
            at += 2;
            while at < bytes.len() && matches!(bytes[at], b'0'..=b'9' | b';' | b'?') { at += 1; }
            if at < bytes.len() && bytes[at].is_ascii_alphabetic() { at += 1; }
        } else {
            let c = text[at..].chars().next().expect("valid boundary");
            out.push(c);
            at += c.len_utf8();
        }
    }
    out.into()
}

fn js_tests(lines: &[&str]) -> Option<ToolFacts> {
    let summary = lines.iter().copied().find(|line| {
        fn is_summary(line: &str) -> bool {
            let Some(mut rest) = crate::strings::trim_js_start(line).strip_prefix("Tests") else { return false; };
            if let Some(after) = rest.strip_prefix(':') { rest = after; }
            if !rest.starts_with(char::is_whitespace) { return false; }
            let end = crate::strings::trim_js_end(line);
            end.strip_suffix(" total").is_some_and(|before| before.chars().last().is_some_and(|c| c.is_ascii_digit()))
                || end.strip_suffix(')').and_then(|before| before.rfind('(').map(|at| &before[at + 1..])).is_some_and(|digits| !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()))
        }
        is_summary(line)
    })?;
    let passed = count(summary, "passed");
    let failed = count(summary, "failed");
    let skipped = count(summary, "skipped") + count(summary, "todo");
    if passed + failed + skipped == 0.0 { return None; }
    let mut found = Vec::new();
    if passed > 0.0 { found.push(num_candidate("passed", passed, Some(summary))); }
    if failed > 0.0 { found.push(num_candidate("failed", failed, Some(summary))); }
    if skipped > 0.0 { found.push(num_candidate("skipped", skipped, Some(summary))); }
    if let Some(time) = lines.iter().copied().find(|line| line.trim_start_matches(char::is_whitespace).strip_prefix("Time:").is_some_and(|rest| rest.starts_with(char::is_whitespace) && rest.trim_start().chars().next().is_some_and(|c| c.is_ascii_digit()))) {
        if let Some(ms) = summary_ms(&time.trim()[5..]) { found.push(num_candidate("duration_ms", ms, Some(time))); }
    }
    for line in lines {
        let trimmed = line.trim_start();
        let vitest = trimmed.strip_prefix("FAIL ").and_then(|rest| {
            let mut words = rest.split_whitespace();
            let _file = words.next();
            if words.next() != Some(">") { return None; }
            Some(rest.split_once("> ")?.1)
        });
        let jest = trimmed.strip_prefix('●').map(str::trim);
        let name = vitest.map(|name| name.split(" > ").last().unwrap_or(name)).or_else(|| jest.map(|name| name.split(" › ").last().unwrap_or(name)));
        if let Some(name) = name.filter(|name| !name.is_empty() && word_boundary_after(name, "Console")) {
            let error = cut(name, 140);
            found.push(candidate("failing_test", error.clone().into(), Some(line)));
            return Some(finish(ToolFacts { kind: Some("test".into()), facts: tally(passed, failed, skipped), error: Some(error), failed: (failed > 0.0).then_some(true), ..none() }, found));
        }
    }
    Some(finish(ToolFacts { kind: Some("test".into()), facts: tally(passed, failed, skipped), failed: (failed > 0.0).then_some(true), ..none() }, found))
}

fn word_boundary_after(text: &str, word: &str) -> bool {
    !text.starts_with(word) || text[word.len()..].chars().next().is_some_and(|c| c.is_alphanumeric() || c == '_')
}

fn summary_ms(line: &str) -> Option<f64> {
    let mut end = line.trim_end();
    if let Some(rest) = end.strip_suffix(')') { end = rest; }
    let (unit, multiplier) = ["ms", "s", "m"].into_iter().find_map(|unit| end.strip_suffix(unit).map(|_before| (unit, if unit == "m" { 60_000.0 } else if unit == "s" { 1000.0 } else { 1.0 })))?;
    let before = end[..end.len() - unit.len()].trim_end();
    let bytes = before.as_bytes();
    let mut at = bytes.len();
    while at > 0 && bytes[at - 1].is_ascii_digit() { at -= 1; }
    if at > 0 && at < bytes.len() && bytes[at - 1] == b'.' { at -= 1; while at > 0 && bytes[at - 1].is_ascii_digit() { at -= 1; } }
    if at == bytes.len() { return None; }
    let n = before[at..].parse::<f64>().ok()?;
    (n.is_finite()).then_some(n * multiplier)
}

fn playwright(lines: &[&str]) -> Option<ToolFacts> {
    let mut passed = 0.0;
    let mut failed = 0.0;
    let mut skipped = 0.0;
    let mut flaky = 0.0;
    let mut claimed = 0;
    let mut duration = None;
    let mut duration_line = None;
    let mut found = Vec::new();
    let running = lines.iter().copied().find(|line| starts_running(line.trim_start()));
    for line in lines.iter().rev().take(40).rev() {
        let Some((number, label)) = playwright_count(line) else { continue; };
        claimed += 1;
        match label { "passed" => passed += number, "failed" => failed += number, "skipped" => skipped += number, _ => flaky += number }
        if number > 0.0 { found.push(num_candidate(label, number, Some(line))); }
        if duration.is_none() { duration = summary_ms(line); if duration.is_some() { duration_line = Some(*line); } }
    }
    if claimed == 0 { return None; }
    let duration = duration?;
    found.push(candidate("runner", "playwright".into(), running));
    if let Some(line) = duration_line { found.push(num_candidate("duration_ms", duration, Some(line))); }
    let mut error = None;
    for line in lines {
        if let Some(title) = playwright_failure(line) {
            let title = cut(title, 140);
            error.get_or_insert_with(|| title.clone());
            if found.iter().filter(|c| c.key == "failing_test").count() < 20 { found.push(candidate("failing_test", title.into(), Some(line))); }
        }
        if line.starts_with(char::is_whitespace) && line.trim_start().strip_prefix("Error:").is_some_and(|rest| rest.starts_with(char::is_whitespace) && rest.trim_start().chars().next().is_some_and(|c| !c.is_whitespace())) && found.iter().filter(|c| c.key == "error_line").count() < 20 {
            let text = cut(line.trim(), 140);
            found.push(candidate("error_line", text.into(), Some(line)));
        }
    }
    let mut facts = tally(passed, failed, skipped);
    if flaky > 0.0 { facts.push(format!("{} flaky", number(flaky))); }
    Some(finish(ToolFacts { kind: Some("test".into()), facts, error, failed: (failed > 0.0).then_some(true), ..none() }, found))
}
fn starts_running(line: &str) -> bool {
    let Some(rest) = line.strip_prefix("Running ") else { return false; };
    let digits = digits_after(rest);
    digits > 0 && rest[digits..].starts_with(" test") && rest[digits..].contains(" using") && rest[digits..].strip_prefix(" test").is_some_and(|r| r.starts_with(' ') || r.starts_with("s "))
}
fn playwright_count(line: &str) -> Option<(f64, &str)> {
    let trimmed = line.trim();
    let mut words = trimmed.split_whitespace();
    let n = words.next()?.parse::<f64>().ok()?;
    let label = words.next()?;
    if !["passed", "failed", "flaky", "skipped"].contains(&label) { return None; }
    let rest = words.collect::<Vec<_>>().join(" ");
    if !rest.is_empty() && !(rest.starts_with('(') && rest.ends_with(')') && !rest[1..rest.len() - 1].contains(['(', ')'])) { return None; }
    Some((n, label))
}
fn playwright_failure(line: &str) -> Option<&str> {
    let trimmed = line.trim_start();
    let digits = digits_after(trimmed);
    if digits == 0 || !trimmed[digits..].starts_with(") ") { return None; }
    let rest = &trimmed[digits + 2..];
    let (_, title) = rest.rsplit_once("›")?;
    if !rest.contains(" › ") { return None; }
    let title = title.trim_end_matches('─').trim_end();
    (!title.is_empty()).then_some(title)
}

fn npm_error(lines: &[&str]) -> Option<ToolFacts> {
    let line = lines.iter().rev().copied().find(|line| line.trim_start().starts_with("npm ERR!"))?;
    let text = line.trim().strip_prefix("npm ERR!").unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() { return None; }
    let text = cut(&text, 140);
    Some(finish(ToolFacts { error: Some(text.clone()), ..none() }, vec![candidate("error_line", text.into(), Some(line))]))
}
fn gh_pr(lines: &[&str], command: &str) -> Option<ToolFacts> {
    if !has_words(command, &["gh", "pr", "create"]) { return None; }
    let url = lines.iter().copied().map(str::trim).find(|line| {
        line.strip_prefix("http://").or_else(|| line.strip_prefix("https://")).is_some_and(|rest| rest.rsplit_once("/pull/").is_some_and(|(_, n)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())))
            && line.bytes().all(|b| !b.is_ascii_whitespace())
    })?;
    let pr_number = url.rsplit("/pull/").next()?.parse::<f64>().ok()?;
    Some(finish(ToolFacts { kind: Some("git".into()), facts: vec![format!("opened #{}", number(pr_number))], ..none() }, vec![candidate("pr_url", url.into(), Some(url)), num_candidate("pr_number", pr_number, Some(url))]))
}
fn has_words(text: &str, words: &[&str]) -> bool {
    let parts = text.split_whitespace().collect::<Vec<_>>();
    parts.windows(words.len()).any(|window| window == words)
}

fn pytest(lines: &[&str]) -> Option<ToolFacts> {
    let summary = lines.iter().rev().copied().find(|line| {
        fn is_summary(line: &str) -> bool {
            let trimmed = crate::strings::trim_js_end(line);
            if !trimmed.starts_with('=') || !trimmed.ends_with('=') { return false; }
            let middle = trimmed.trim_matches('=');
            let Some((_, time)) = middle.rsplit_once(" in ") else { return false; };
            let time = time.trim();
            let Some(seconds) = time.split(' ').next() else { return false; };
            seconds.strip_suffix('s').is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit() || b == b'.')) && (time.ends_with(')') || !time.contains(' '))
        }
        is_summary(line)
    })?;
    let passed = count(summary, "passed");
    let failed = count(summary, "failed") + count(summary, "errors") + count(summary, "error");
    let skipped = count(summary, "skipped");
    if passed + failed + skipped == 0.0 { return None; }
    let mut found = vec![candidate("runner", "pytest".into(), Some(summary))];
    if passed > 0.0 { found.push(num_candidate("passed", passed, Some(summary))); }
    if failed > 0.0 { found.push(num_candidate("failed", failed, Some(summary))); }
    if skipped > 0.0 { found.push(num_candidate("skipped", skipped, Some(summary))); }
    let failure = lines.iter().copied().find(|line| line.strip_prefix("FAILED ").or_else(|| line.strip_prefix("ERROR ")).is_some_and(|rest| rest.chars().next().is_some_and(|c| !c.is_whitespace())));
    let error = failure.map(|line| cut(line.split_once(' ').map(|(_, rest)| rest).unwrap_or(line), 140));
    if let Some(error) = &error { found.push(candidate("failing_test", error.clone().into(), failure)); }
    Some(finish(ToolFacts { kind: Some("test".into()), facts: tally(passed, failed, skipped), error, failed: (failed > 0.0).then_some(true), ..none() }, found))
}

fn cargo_or_go(lines: &[&str]) -> Option<ToolFacts> {
    let results = lines.iter().copied().filter(|line| line.starts_with("test result: ok.") || line.starts_with("test result: FAILED.")).collect::<Vec<_>>();
    if !results.is_empty() {
        let passed = results.iter().map(|line| count(line, "passed")).sum::<f64>();
        let failed = results.iter().map(|line| count(line, "failed")).sum::<f64>();
        let ignored = results.iter().map(|line| count(line, "ignored")).sum::<f64>();
        let fail = lines.iter().copied().find(|line| line.starts_with("test ") && line.ends_with(" ... FAILED") && line[5..].chars().next().is_some_and(|c| !c.is_whitespace()));
        let name = fail.map(|line| &line[5..line.len() - 11]);
        let last = results[results.len() - 1];
        let mut found = vec![candidate("runner", "cargo".into(), Some(last)), num_candidate("binaries", results.len() as f64, Some(last))];
        if passed > 0.0 { found.push(num_candidate("passed", passed, Some(last))); }
        if failed > 0.0 { found.push(num_candidate("failed", failed, Some(last))); }
        if ignored > 0.0 { found.push(num_candidate("ignored", ignored, Some(last))); }
        if let Some(name) = name { found.push(candidate("failing_test", cut(name, 140).into(), fail)); }
        return Some(finish(ToolFacts { kind: Some("test".into()), facts: tally(passed, failed, ignored), error: name.map(|name| cut(name, 140)), failed: (failed > 0.0).then_some(true), ..none() }, found));
    }
    let verbose = lines.iter().copied().filter(|line| line.trim_start().starts_with("--- PASS:") || line.trim_start().starts_with("--- FAIL:")).collect::<Vec<_>>();
    let packages = lines.iter().copied().filter(|line| go_package(line)).collect::<Vec<_>>();
    if !verbose.is_empty() || !packages.is_empty() {
        let fail = lines.iter().copied().find(|line| line.trim_start().starts_with("--- FAIL: ") && line.trim_start()[10..].chars().next().is_some_and(|c| !c.is_whitespace()));
        let name = fail.and_then(|line| line.trim_start().strip_prefix("--- FAIL: ")?.split_whitespace().next());
        if !verbose.is_empty() {
            let failed = verbose.iter().filter(|line| line.contains("--- FAIL:")).count() as f64;
            let first = verbose[0];
            let mut found = vec![candidate("runner", "go".into(), Some(first)), num_candidate("passed", verbose.len() as f64 - failed, Some(first)), num_candidate("failed", failed, Some(first))];
            if let Some(name) = name { found.push(candidate("failing_test", cut(name, 140).into(), fail)); }
            return Some(finish(ToolFacts { kind: Some("test".into()), facts: tally(verbose.len() as f64 - failed, failed, 0.0), error: name.map(|name| cut(name, 140)), failed: (failed > 0.0).then_some(true), ..none() }, found));
        }
        let failed = packages.iter().filter(|line| line.starts_with("FAIL")).count() as f64;
        let ok = packages.len() as f64 - failed;
        let first = packages[0];
        let found = vec![candidate("runner", "go".into(), Some(first)), num_candidate("passed", ok, Some(first)), num_candidate("failed", failed, Some(first))];
        let mut facts = Vec::new();
        if ok > 0.0 { facts.push(format!("{} ok", plural(ok, "package"))); }
        if failed > 0.0 { facts.push(format!("{} failed", number(failed))); }
        return Some(finish(ToolFacts { kind: Some("test".into()), facts, error: name.map(|name| cut(name, 140)), failed: (failed > 0.0).then_some(true), ..none() }, found));
    }
    None
}
fn go_package(line: &str) -> bool {
    let Some(rest) = line.strip_prefix("ok").or_else(|| line.strip_prefix("FAIL")) else { return false; };
    if !rest.starts_with(char::is_whitespace) { return false; }
    let rest = rest.trim_start_matches(char::is_whitespace);
    let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
    let (package, rest) = rest.split_at(end);
    if package.is_empty() { return false; }
    let word = rest.trim();
    word == "(cached)" || word.strip_suffix('s').is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit() || b == b'.'))
}

fn compiler(lines: &[&str]) -> Option<ToolFacts> {
    let mut rows = Vec::new();
    let mut files = Vec::<String>::new();
    let mut errors = 0.0;
    for line in lines {
        let Some(m) = compiler_error(line) else { continue; };
        errors += 1.0;
        if !files.contains(&m.0) { files.push(m.0.clone()); }
        if rows.len() < MAX_ROWS { rows.push(FactRow { file: Some(m.0), line: Some(m.1), text: format!("{}: {}", m.2, m.3) }); }
    }
    if errors > 0.0 {
        let first = rows.first();
        let source = lines.iter().copied().find(|line| compiler_error(line).is_some()).unwrap_or("");
        let mut found = vec![num_candidate("errors", errors, Some(source)), num_candidate("files", files.len() as f64, Some(source))];
        let error = first.map(|row| cut(&format!("{}:{}: {}", row.file.as_deref().unwrap_or(""), number(row.line.unwrap_or(0.0)), row.text), 140));
        if let Some(error) = &error { found.push(candidate("error_line", error.clone().into(), Some(source))); }
        return Some(finish(ToolFacts { kind: Some("typecheck".into()), facts: vec![format!("{} in {}", plural(errors, "error"), plural(files.len() as f64, "file"))], error, failed: Some(true), rows: Some(rows), ..none() }, found));
    }
    let problems = lines.iter().copied().find(|line| {
        let rest = line.trim_start().strip_prefix("✖ ").unwrap_or("");
        let digits = digits_after(rest);
        digits > 0 && rest[digits..].starts_with(" problem") && rest.contains(" (")
    })?;
    let e = count(problems, "errors") + count(problems, "error");
    let w = count(problems, "warnings") + count(problems, "warning");
    let mut file = "";
    let mut first = None;
    for line in lines {
        let trimmed = line.trim();
        if path_line(trimmed) && !starts_diagnostic(line) { file = trimmed; }
        if let Some((row, message)) = eslint_error(line) && first.is_none() { first = Some(cut(&format!("{file}:{row}: {message}"), 140)); }
    }
    let mut facts = Vec::new();
    if e > 0.0 { facts.push(plural(e, "error")); }
    if w > 0.0 { facts.push(plural(w, "warning")); }
    let mut found = Vec::new();
    if e > 0.0 { found.push(num_candidate("errors", e, Some(problems))); }
    if w > 0.0 { found.push(num_candidate("warnings", w, Some(problems))); }
    if let Some(first) = &first { found.push(candidate("error_line", first.clone().into(), Some(problems))); }
    Some(finish(ToolFacts { kind: Some("build".into()), facts, error: first, failed: (e > 0.0).then_some(true), ..none() }, found))
}
fn compiler_error(line: &str) -> Option<(String, f64, String, String)> {
    if line.is_empty() || line.starts_with(char::is_whitespace) || !line.contains(" error ") { return None; }
    for (marker, close) in [("): error ", '('), (": error ", ':')] {
        if let Some(at) = line.find(marker) {
            if close != '(' { continue; }
            let before = &line[..at];
            let open = before.rfind('(')?;
            let location = &before[open + 1..];
            let (row, col) = location.split_once(',')?;
            if row.is_empty() || col.is_empty() || !row.bytes().all(|b| b.is_ascii_digit()) || !col.bytes().all(|b| b.is_ascii_digit()) { continue; }
            let path = &before[..open];
            if path.contains('(') || path.is_empty() { continue; }
            return compiler_tail(path, row, &line[at + marker.len()..]);
        }
    }
    let marker = " - error ";
    let at = line.find(marker)?;
    let mut tail = line[..at].rsplitn(3, ':');
    let col = tail.next()?;
    let row = tail.next()?;
    let path = tail.next()?;
    if path.is_empty() || col.is_empty() || row.is_empty() || !col.bytes().all(|b| b.is_ascii_digit()) || !row.bytes().all(|b| b.is_ascii_digit()) { return None; }
    compiler_tail(path, row, &line[at + marker.len()..])
}
fn compiler_tail(path: &str, row: &str, rest: &str) -> Option<(String, f64, String, String)> {
    let rest = rest.strip_prefix("TS")?;
    let digits = digits_after(rest);
    if digits == 0 || !rest[digits..].starts_with(": ") { return None; }
    Some((path.into(), row.parse().ok()?, format!("TS{}", &rest[..digits]), rest[digits + 2..].into()))
}
fn path_line(line: &str) -> bool {
    if line.starts_with(char::is_whitespace) || line.starts_with("/ ") { return false; }
    let allowed = line.bytes().all(|b| b.is_ascii_alphanumeric() || b"_.@/-".contains(&b));
    allowed && line.rsplit_once('.').is_some_and(|(_, extension)| !extension.is_empty() && extension.bytes().all(|b| b.is_ascii_alphabetic()))
}
fn starts_diagnostic(line: &str) -> bool {
    let trimmed = line.trim_start();
    digits_after(trimmed) > 0 && trimmed.split_once(':').is_some_and(|(_, rest)| digits_after(rest) > 0)
}
fn eslint_error(line: &str) -> Option<(f64, &str)> {
    if !line.starts_with(char::is_whitespace) { return None; }
    let trimmed = line.trim_start();
    let at = trimmed.find(':')?;
    let row = &trimmed[..at];
    if row.is_empty() || !row.bytes().all(|b| b.is_ascii_digit()) { return None; }
    let rest = &trimmed[at + 1..];
    let col = digits_after(rest);
    if col == 0 || !rest[col..].starts_with(char::is_whitespace) { return None; }
    let message = rest[col..].trim_start_matches(char::is_whitespace).strip_prefix("error").filter(|rest| rest.starts_with(char::is_whitespace))?.trim_start_matches(char::is_whitespace);
    let end = message.find("  ")?;
    let (body, rule) = message.split_at(end);
    if body.is_empty() || rule.trim().is_empty() || rule.trim().contains(char::is_whitespace) { return None; }
    Some((row.parse().ok()?, body))
}

/// A line whose first colon is a clock's (`Thu Dec 31 04:34:32 UTC`, a log's timestamp), which has the shape of a search hit.
fn clock(line: &str) -> bool {
    let Some((head, rest)) = line.split_once(':') else { return false };
    let before = head.trim_end_matches(|c: char| c.is_ascii_digit());
    let sixty = |at: usize| matches!(rest.as_bytes().get(at..at + 2), Some([b'0'..=b'5', b'0'..=b'9']));
    (1..=2).contains(&(head.len() - before.len()))
        && before.chars().next_back().is_none_or(|c| c.is_whitespace() || "T[(".contains(c))
        && sixty(0) && rest.as_bytes().get(2) == Some(&b':') && sixty(3)
        && !rest.as_bytes().get(5).is_some_and(|b| b.is_ascii_digit() || *b == b':')
}
fn grep_shape(line: &str) -> Option<(&str, &str, &str)> {
    if line.starts_with(char::is_whitespace) || clock(line) { return None; }
    let colon = line.find(':')?;
    let mut at = colon + 1;
    let row = colon;
    let digits = digits_after(&line[at..]);
    if digits == 0 { return None; }
    at += digits;
    if line[at..].starts_with(':') {
        let col = digits_after(&line[at + 1..]);
        if col > 0 && line[at + 1 + col..].starts_with(':') { at += col + 1; }
    }
    if !line[at..].starts_with(':') { return None; }
    Some((&line[..row], &line[colon + 1..row + digits + 1], &line[at + 1..]))
}
fn grep_hits(lines: &[&str]) -> Option<ToolFacts> {
    let shaped = lines.iter().copied().filter(|line| !crate::strings::trim_js(line).is_empty()).collect::<Vec<_>>();
    if shaped.is_empty() { return None; }
    let mut rows = Vec::new();
    let mut files = Vec::<String>::new();
    let mut matched = 0.0;
    for line in &shaped {
        if let Some((file, row, text)) = grep_shape(line) {
            matched += 1.0;
            if !file.contains(" - ") {
                if !files.iter().any(|f| f == file) { files.push(file.into()); }
                if rows.len() < MAX_ROWS { rows.push(FactRow { file: Some(file.into()), line: row.parse::<f64>().ok(), text: text.trim().into() }); }
            }
        }
    }
    if matched == 0.0 || matched < shaped.len() as f64 * 0.8 { return None; }
    let first = shaped[0];
    Some(finish(ToolFacts { kind: Some("search".into()), facts: vec![format!("{} in {}", plural(matched, "result"), plural(files.len() as f64, "file"))], rows: Some(rows), ..none() }, vec![num_candidate("results", matched, Some(first)), num_candidate("files", files.len() as f64, Some(first))]))
}

fn git(lines: &[&str], command: &str) -> Option<ToolFacts> {
    let stat = lines.iter().rev().copied().find(|line| git_stat(line));
    if let Some(stat) = stat {
        let files = ["files", "file"].into_iter().map(|word| count(stat, word)).find(|n| *n > 0.0).unwrap_or(0.0);
        let added = ["insertions", "insertion"].into_iter().map(|word| count(stat, word)).find(|n| *n > 0.0).unwrap_or(0.0);
        let removed = ["deletions", "deletion"].into_iter().map(|word| count(stat, word)).find(|n| *n > 0.0).unwrap_or(0.0);
        let mut change = Vec::new();
        if added > 0.0 { change.push(format!("+{}", number(added))); }
        if removed > 0.0 { change.push(format!("−{}", number(removed))); }
        let mut rows = Vec::new();
        for line in lines {
            let trimmed = line.trim_start();
            let Some((file, rest)) = trimmed.split_once(" | ") else { continue; };
            if file.is_empty() { continue; }
            let number = digits_after(rest.trim_start());
            if number == 0 { continue; }
            rows.push(FactRow { file: Some(file.trim_end().into()), text: line.trim().into(), line: None });
        }
        rows.truncate(MAX_ROWS);
        let mut facts = vec![plural(files, "file")];
        if !change.is_empty() { facts.push(change.join(" ")); }
        return Some(finish(ToolFacts { kind: Some("git".into()), facts, rows: Some(rows), ..none() }, vec![num_candidate("files", files, Some(stat)), num_candidate("insertions", added, Some(stat)), num_candidate("deletions", removed, Some(stat))]));
    }
    if !git_status(command) { return None; }
    let mut changed = 0.0;
    let mut added = 0.0;
    let mut rows = Vec::new();
    let short = lines.iter().copied().filter(|line| !crate::strings::trim_js(line).is_empty()).collect::<Vec<_>>();
    if !short.is_empty() && short.iter().all(|line| line.starts_with("## ") || git_short(line)) {
        for line in &short {
            if line.starts_with("##") { continue; }
            let code = &line[..2];
            if code == "??" || code.contains('A') { added += 1.0; } else { changed += 1.0; }
            if rows.len() < MAX_ROWS { rows.push(FactRow { file: Some(line[3..].into()), text: (*line).into(), line: None }); }
        }
    } else if lines.iter().any(|line| line.starts_with("On branch ") || line.starts_with("HEAD detached")) {
        let mut untracked = false;
        for line in lines {
            if line.starts_with("Untracked files:") { untracked = true; }
            else if line.chars().next().is_some_and(|c| !c.is_whitespace()) && !line.starts_with('(') { untracked = false; }
            let rest = line.strip_prefix('\t').unwrap_or("");
            if let Some((kind, path)) = ["modified", "deleted", "renamed", "new file", "typechange"].into_iter().find_map(|kind| rest.strip_prefix(kind).and_then(|r| r.strip_prefix(':').map(|path| (kind, path.trim_start())))) {
                if path.is_empty() { continue; }
                if kind == "new file" { added += 1.0; } else { changed += 1.0; }
                if rows.len() < MAX_ROWS { rows.push(FactRow { file: Some(path.into()), text: line.trim().into(), line: None }); }
            } else if untracked && line.starts_with('\t') && line[1..].chars().next().is_some_and(|c| !c.is_whitespace()) {
                added += 1.0;
                if rows.len() < MAX_ROWS { rows.push(FactRow { file: Some(line.trim().into()), text: line.trim().into(), line: None }); }
            }
        }
        if changed + added == 0.0 { return Some(ToolFacts { kind: Some("git".into()), facts: vec!["clean".into()], ..none() }); }
    } else { return None; }
    if changed + added == 0.0 { return None; }
    let mut facts = Vec::new();
    if changed > 0.0 { facts.push(format!("{} changed", number(changed))); }
    if added > 0.0 { facts.push(format!("{} new", number(added))); }
    let mut found = Vec::new();
    if changed > 0.0 { found.push(num_candidate("changed", changed, short.first().copied())); }
    if added > 0.0 { found.push(num_candidate("new", added, short.first().copied())); }
    Some(finish(ToolFacts { kind: Some("git".into()), facts, rows: Some(rows), ..none() }, found))
}
fn git_stat(line: &str) -> bool {
    let line = line.trim();
    let digits = digits_after(line);
    if digits == 0 { return false; }
    let rest = &line[digits..];
    let Some(rest) = rest.strip_prefix(" ") else { return false; };
    let Some(rest) = rest.strip_prefix("files").or_else(|| rest.strip_prefix("file")) else { return false; };
    let Some(rest) = rest.strip_prefix(" changed") else { return false; };
    if rest.is_empty() { return true; }
    let Some(rest) = rest.strip_prefix(", ") else { return false; };
    let groups = rest.split(", ").collect::<Vec<_>>();
    if groups.len() > 2 { return false; }
    for group in groups {
        let mut parts = group.splitn(2, ' ');
        let Some(number) = parts.next() else { return false; };
        if number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit()) { return false; }
        let word = parts.next().unwrap_or("");
        match word {
            "insertion(+)" | "insertions(+)" | "deletion(-)" | "deletions(-)" => {}
            _ => return false,
        }
    }
    true
}
fn git_short(line: &str) -> bool {
    line.len() >= 4 && line.as_bytes()[2] == b' ' && !line.as_bytes()[3].is_ascii_whitespace() && line.as_bytes()[..2].iter().all(|b| b" MADRCU?!".contains(b))
}
fn git_status(command: &str) -> bool {
    let words = command.split_whitespace().collect::<Vec<_>>();
    words.windows(2).any(|w| w[0] == "git" && w[1] == "status") || words.windows(2).enumerate().any(|(i, w)| w[0] == "git" && w[1].starts_with('-') && words[i + 2..].iter().take_while(|w| w.starts_with('-')).count() + i + 2 < words.len() && words[words[i + 2..].iter().take_while(|w| w.starts_with('-')).count() + i + 2] == "status")
}

fn install(lines: &[&str]) -> Option<ToolFacts> {
    for line in lines {
        if let Some(installed) = line.strip_prefix("Successfully installed ") {
            let count = installed.split_whitespace().count() as f64;
            return Some(finish(ToolFacts { kind: Some("install".into()), facts: vec![format!("installed {}", plural(count, "package"))], ..none() }, vec![num_candidate("packages_added", count, Some(line))]));
        }
        for label in ["added", "removed", "changed"] {
            if unpackaged(line, label).is_none() { continue; }
            let mut facts = Vec::new();
            let mut found = Vec::new();
            for (label, key) in [("added", "packages_added"), ("removed", "packages_removed"), ("changed", "packages_changed")] {
                if let Some(n) = unpackaged(line, label) {
                    facts.push(format!("{label} {}", plural(n, "package")));
                    found.push(num_candidate(key, n, Some(line)));
                }
            }
            if let Some(n) = unpackaged(line, "audited") { found.push(num_candidate("audited", n, Some(line))); }
            if let Some(at) = line.rfind(" in ") && let Some(ms) = summary_ms(&line[at + 4..]) { found.push(num_candidate("duration_ms", ms, Some(line))); }
            if let Some(vulnerabilities) = lines.iter().copied().find_map(|l| l.strip_prefix("found ").and_then(|rest| rest.split_whitespace().next()).and_then(|n| n.parse::<f64>().ok()).filter(|_| l.contains(" vulnerabilit"))) {
                found.push(num_candidate("vulnerabilities", vulnerabilities, lines.iter().copied().find(|l| l.starts_with("found "))));
            }
            return Some(finish(ToolFacts { kind: Some("install".into()), facts, ..none() }, found));
        }
        if line.starts_with("up to date, audited ") {
            let audited = unpackaged(line, "audited");
            return Some(finish(ToolFacts { kind: Some("install".into()), facts: vec!["up to date".into()], ..none() }, audited.map_or_else(Vec::new, |n| vec![num_candidate("audited", n, Some(line))])));
        }
        if let Some(rest) = line.strip_prefix("Packages: +") {
            let digits = digits_after(rest);
            if digits > 0 {
                let n = rest[..digits].parse::<f64>().ok()?;
                return Some(finish(ToolFacts { kind: Some("install".into()), facts: vec![format!("added {}", plural(n, "package"))], ..none() }, vec![num_candidate("packages_added", n, Some(line))]));
            }
        }
    }
    None
}
fn unpackaged(line: &str, label: &str) -> Option<f64> {
    let mut start = 0;
    while let Some(at) = line[start..].find(label) {
        let at = start + at;
        let rest = line[at + label.len()..].trim_start();
        let digits = digits_after(rest);
        if digits > 0 && rest[digits..].starts_with(" package") { return rest[..digits].parse().ok(); }
        start = at + 1;
    }
    None
}

fn json_facts(output: &str) -> Option<ToolFacts> {
    let text = crate::strings::trim_js(output);
    if !text.starts_with('[') || !text.ends_with(']') { return None; }
    let array = serde_json::from_str::<Value>(text).ok()?.as_array().cloned()?;
    let n = array.len() as f64;
    let evidence = crate::strings::utf16_slice(text, 0, 200);
    Some(finish(ToolFacts { kind: Some("json".into()), facts: vec![if n == 0.0 { "no items".into() } else { plural(n, "item") }], ..none() }, vec![num_candidate("items", n, Some(&evidence))]))
}

/// What a finished call's output says, when a parser is sure of it; otherwise no facts. A running call claims nothing.
pub fn tool_facts(item: &ToolItem) -> ToolFacts {
    if item.status == "running" || crate::strings::trim_js(&item.output).is_empty() { return none(); }
    let text = strip_ansi(&item.output);
    let all = text.split('\n').collect::<Vec<_>>();
    let lines = all.iter().take(MAX_LINES).copied().collect::<Vec<_>>();
    let seen = if item.truncated { lines.iter().take(100).chain(all.iter().rev().take(200).rev()).copied().collect::<Vec<_>>() } else { lines.clone() };
    // Most outputs name no error and no package, and one look at the whole text says so for all its lines.
    let says = |words: &[&str]| words.iter().any(|word| text.contains(word));
    let args = tool_args(&item.args);
    let command = args.get("command").or_else(|| args.get("cmd")).map(|value| js_string(value)).unwrap_or_default();
    if matches!(item.category.as_str(), "command" | "other" | "search") {
        if item.category != "search" {
            if let Some(found) = js_tests(&seen).or_else(|| playwright(&seen)).or_else(|| pytest(&seen)).or_else(|| cargo_or_go(&seen)).or_else(|| says(&["error", " problem"]).then(|| compiler(&seen)).flatten()).or_else(|| git(&seen, &command)).or_else(|| gh_pr(&seen, &command)).or_else(|| says(&["ackage", "Successfully installed ", "up to date, "]).then(|| install(&seen)).flatten()) { return found; }
            if item.status == "error" && let Some(found) = npm_error(&seen) { return found; }
        }
        if !item.truncated && let Some(found) = grep_hits(&lines).or_else(|| json_facts(&text)) {
            if item.category != "search" || matches!(found.kind.as_deref(), Some("search" | "json")) { return found; }
        }
    }
    decided_facts(item).unwrap_or_else(none)
}

/// What the optional model read in an output no parser here knows (the server checked it against the text).
pub(crate) fn decided_facts(item: &ToolItem) -> Option<ToolFacts> {
    let decided = item.extra.get("decided")?;
    let facts: Vec<String> = decided.get("facts")?.as_array()?.iter().filter_map(Value::as_str).map(str::to_string).collect();
    if facts.is_empty() { return None; }
    let test = item.extra.get("toolKind").and_then(Value::as_str) == Some("test");
    Some(ToolFacts {
        kind: test.then(|| "test".into()),
        facts,
        error: decided.get("error").and_then(Value::as_str).map(str::to_string),
        failed: (decided.get("failed") == Some(&Value::Bool(true))).then_some(true),
        ..none()
    })
}
fn js_string(value: &Value) -> String {
    match value { Value::String(value) => value.clone(), Value::Null => "".into(), Value::Bool(value) => value.to_string(), Value::Number(value) => value.to_string(), Value::Array(values) => values.iter().map(js_string).collect::<Vec<_>>().join(","), Value::Object(_) => "[object Object]".into() }
}

/// Whether one output line names a failed test, as the web's `Output` colours it
/// (`/^\s*(?:FAIL\b|×\s)/` in `ToolBody.tsx`): a leading `FAIL` at a word boundary,
/// or a leading `×` followed by whitespace.
pub fn test_failure_line(line: &str) -> bool {
    let rest = line.trim_start();
    if let Some(after) = rest.strip_prefix("FAIL") {
        let boundary = after.chars().next().is_none_or(|c| !(c.is_ascii_alphanumeric() || c == '_'));
        if boundary { return true; }
    }
    rest.strip_prefix('×').is_some_and(|after| after.chars().next().is_some_and(char::is_whitespace))
}

/// How far a running command has got (`testProgress`): the reading itself is in `progress.rs`, shared with `awui jobwatch`.
pub fn test_progress(output: &str) -> Option<TestProgress> { crate::progress::read_output(output) }
pub(crate) fn running_tests(text: &str) -> Option<f64> {
    let rest = text.strip_prefix("Running ")?;
    let digits = digits_after(rest);
    if digits == 0 { return None; }
    let tail = &rest[digits..];
    if !(tail.starts_with(" test ") || tail.starts_with(" tests ")) { return None; }
    rest[..digits].parse().ok()
}
pub(crate) fn after_number(text: &str, prefix: &str, next: &str) -> Option<f64> {
    let rest = text.strip_prefix(prefix)?;
    let digits = digits_after(rest);
    if digits == 0 || !rest[digits..].starts_with(next) { return None; }
    let after = &rest[digits + next.len()..];
    if next == " test" && !after.is_empty() && !after.starts_with('s') { return None; }
    Some(rest[..digits].parse().ok()?)
}
pub(crate) fn pw_counter(text: &str) -> Option<(f64, f64, &str)> {
    let rest = text.strip_prefix('[')?;
    let (n, rest) = rest.split_once('/')?;
    let (total, name) = rest.split_once("] ")?;
    if n.is_empty() || total.is_empty() || !n.bytes().all(|b| b.is_ascii_digit()) || !total.bytes().all(|b| b.is_ascii_digit()) || !name.contains(" › ") { return None; }
    Some((n.parse().ok()?, total.parse().ok()?, name))
}
pub(crate) fn pw_report(line: &str) -> Option<(char, f64, &str)> {
    let trimmed = line.trim_start();
    let symbol = trimmed.chars().next()?;
    if !matches!(symbol, '✓' | '✘' | '×' | '✔' | '-') { return None; }
    let rest = trimmed[symbol.len_utf8()..].trim_start();
    let digits = digits_after(rest);
    let name = rest[digits..].strip_prefix(' ')?;
    if digits > 0 && name.starts_with('[') && name.contains(" › ") { Some((symbol, rest[..digits].parse().ok()?, name)) } else { None }
}
pub(crate) fn strip_duration(name: &str) -> &str {
    let Some(rest) = name.strip_suffix(')') else { return name.trim(); };
    let Some(at) = rest.rfind(" (") else { return name.trim(); };
    if summary_ms(&rest[at + 1..]).is_some() { name[..at].trim_end() } else { name.trim() }
}
pub(crate) fn numbered_failure(line: &str) -> Option<f64> {
    let rest = line.strip_prefix("  ")?;
    if rest.starts_with(' ') { return None; }
    let digits = digits_after(rest);
    (digits > 0 && rest[digits..].starts_with(") [")).then(|| rest[..digits].parse().ok()).flatten()
}
pub(crate) fn pytest_letters(line: &str) -> Option<(&str, &str, f64)> {
    let (name, rest) = line.split_once(char::is_whitespace)?;
    if !name.ends_with(".py") || name.is_empty() { return None; }
    let rest = rest.trim_start();
    let (letters, percent) = rest.split_once(char::is_whitespace)?;
    if letters.is_empty() || !letters.bytes().all(|b| b".FEsxX".contains(&b)) { return None; }
    Some((name, letters, parse_percent(percent.trim())?))
}
pub(crate) fn pytest_verbose(line: &str) -> Option<(&str, &str, f64)> {
    let (name, rest) = line.split_once(char::is_whitespace)?;
    if !name.contains("::") { return None; }
    let (outcome, percent) = rest.trim_start().split_once(char::is_whitespace)?;
    if !["PASSED", "FAILED", "ERROR", "SKIPPED", "XFAIL", "XPASS"].contains(&outcome) { return None; }
    Some((name, outcome, parse_percent(percent.trim())?))
}
fn parse_percent(text: &str) -> Option<f64> {
    let text = text.strip_prefix('[')?.trim_start();
    let digits = digits_after(text);
    (digits > 0 && text[digits..].trim_start() == "%]").then(|| text[..digits].parse().ok()).flatten()
}
pub(crate) fn cargo_test_line(line: &str) -> Option<(&str, &str)> {
    let rest = line.strip_prefix("test ")?;
    let (name, outcome) = rest.split_once(" ... ")?;
    if name.is_empty() || name.chars().next().is_some_and(char::is_whitespace) || !["ok", "FAILED", "ignored"].contains(&outcome) { return None; }
    Some((name, outcome))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn bash(output: &str, command: &str) -> ToolItem { ToolItem { output: output.into(), args: serde_json::json!({"command":command}).to_string(), ..ToolItem::new("t", "bash", "command") } }
    #[test]
    fn a_models_reading_shows_only_where_no_parser_reads() {
        let mut odd = bash("3 scenarios ok, 1 broken", "./verify.sh");
        odd.extra = serde_json::json!({ "toolKind": "test", "decided": { "by": "chat", "facts": ["3 scenarios ok"], "error": "checkout", "failed": true, "at": 1 } }).as_object().unwrap().clone();
        let read = tool_facts(&odd);
        assert_eq!((read.kind.as_deref(), read.facts, read.error.as_deref(), read.failed), (Some("test"), vec!["3 scenarios ok".to_string()], Some("checkout"), Some(true)));
        odd.output = " Tests  2 passed (2)".into();
        assert_eq!(tool_facts(&odd).facts, ["2 passed"]);
    }

    #[test]
    fn claims_only_test_output_that_has_a_real_summary() {
    assert_eq!(count("1 passed", "passed"), 1.0);
    assert_eq!(["files", "file"].into_iter().map(|word| count("1 file changed", word)).find(|n| *n > 0.0), Some(1.0));
        let facts = tool_facts(&bash("FAIL tests/x > adds\n Tests  1 failed | 2 passed (3)", "npm test"));
        assert_eq!(facts.facts, ["2 passed", "1 failed"]);
        assert_eq!(facts.error.as_deref(), Some("adds"));
        assert_eq!(facts.failed, Some(true));
        assert_eq!(tool_facts(&bash("the release passed, I think", "npm test")).facts, Vec::<String>::new());
    }
    #[test]
    fn keeps_candidates_and_their_bounded_evidence() {
        let output = "  1) [chromium] › a.spec.ts:1:1 › suite › pays ───\n  1 failed\n  26 passed (1.3m)";
        let facts = tool_facts(&bash(output, "npx playwright test"));
        assert_eq!(facts.facts, ["26 passed", "1 failed"]);
        assert_eq!(facts.error.as_deref(), Some("pays"));
        assert!(facts.candidates.unwrap().iter().any(|c| c.key == "duration_ms" && c.value == 78_000.0));
    }
    #[test]
    fn folds_rust_go_and_pytest_runs() {
        let cargo = tool_facts(&bash("test tests::adds ... FAILED\ntest result: FAILED. 1 passed; 1 failed; 0 ignored;\ntest result: ok. 4 passed; 0 failed; 1 ignored;", "cargo test"));
        assert_eq!(cargo.facts, ["5 passed", "1 failed", "1 skipped"]);
        assert_eq!(tool_facts(&bash("ok  \tex.com/a\t0.003s", "go test ./...")).facts, ["1 package ok"]);
        assert_eq!(tool_facts(&bash("FAILED tests/a.py::x - bad\n===== 1 failed, 2 passed in 0.12s =====", "pytest")).error.as_deref(), Some("tests/a.py::x - bad"));
    }
    #[test]
    fn reads_compiler_search_git_install_and_json() {
        let errors = tool_facts(&bash("src/a.ts:3:7 - error TS2304: Cannot find name 'x'.\nsrc/b.ts:9:1 - error TS1005: ';' expected.", "npx tsc"));
        assert_eq!(errors.facts, ["2 errors in 2 files"]);
        assert_eq!(errors.rows.unwrap()[0].line, Some(3.0));
        let search = tool("grep", "search", "a.ts:1:x\na.ts:2:y");
        assert_eq!(tool_facts(&search).facts, ["2 results in 1 file"]);
        for clock in ["Thu Dec 31 04:34:32 UTC 2026\nLinux box 7.3.9 #1 SMP Thu, 10 Dec 2026 12:21:11 +0000 x86_64", "12:01:02 up", "2026-12-31T04:34:32: ready\n[04:34:33] listening"] {
            assert!(tool_facts(&bash(clock, "date -u")).facts.is_empty(), "a clock is not a file and its line: {clock}");
        }
        assert_eq!(tool_facts(&tool("grep", "search", "test 01.ts:12:34:foo\n12:34:5:foo")).facts, ["2 results in 2 files"]);
        assert_eq!(tool_facts(&bash(" README.md | 2 +-\n 1 file changed, 1 insertion(+)", "git diff --stat")).facts, ["1 file", "+1"]);
        assert_eq!(tool_facts(&bash("added 12 packages, and audited 13 packages in 2s", "npm i")).facts, ["added 12 packages"]);
        assert_eq!(tool_facts(&ToolItem { output: "[1,2]".into(), ..ToolItem::new("t", "other", "other") }).facts, ["2 items"]);
    }
    #[test]
    fn bounds_claimed_lines_and_rejects_running_output() {
        let input = format!("{}\n Tests  5 passed (5)", vec!["x"; 700].join("\n"));
        assert_eq!(tool_facts(&bash(&input, "npm test")).facts, Vec::<String>::new());
        let mut running = bash(" Tests  1 passed (1)", "npm test");
        running.status = "running".into();
        assert_eq!(tool_facts(&running).facts, Vec::<String>::new());
    }
    fn tool(name: &str, category: &str, output: &str) -> ToolItem { ToolItem { output: output.into(), ..ToolItem::new("t", name, category) } }
    #[test]
    fn marks_only_real_failure_lines() {
        assert!(test_failure_line("FAIL tests/x.test.ts > adds"));
        assert!(test_failure_line("  FAIL"));
        assert!(test_failure_line("\t× flaky thing"));
        assert!(!test_failure_line("FAILURE is not this"));
        assert!(!test_failure_line("×"));
        assert!(!test_failure_line("test x ... FAILED"));
        assert!(!test_failure_line(""));
    }
    #[test]
    fn reads_announced_test_progress() {
        let progress = test_progress("Running 2 tests using 2 workers\n[1/2] [p] › a.spec.ts › first\n ✓ 2 [p] › a.spec.ts › second (1.2s)").unwrap();
        assert_eq!((progress.done, progress.total, progress.failed), (2.0, 2.0, 0.0));
        assert_eq!(progress.current.as_deref(), Some("[p] › a.spec.ts › second"));
    }
}
