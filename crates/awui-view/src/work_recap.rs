//! A Work recap is an evidence index, not an AI summary (`src/web/work-recap.ts`, ported). The server's tool
//! items and actual pending requests are its only sources. This also ports `src/shared/output-facts.ts`'s
//! `toolFacts` and the parsers it calls: recaps must read measured test/build/typecheck results, never infer an
//! optimistic pass from a sentence. The unrelated live `testProgress` parser is outside this module's scope.

use crate::turns::{ChatItem, ToolItem, Turn};
use crate::words::relative_path;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};

const FILE_THRESHOLD: usize = 3;
const MAX_FILES: usize = 8;
const MAX_TESTS: usize = 6;
const MAX_ISSUES: usize = 6;
const MAX_PENDING: usize = 4;
const MAX_LINES: usize = 600;
const MAX_ROWS: usize = 50;

/// The kind of evidence a recap row opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EvidenceKind { Edit, Test, Error, Waiting }

/// A link to a real changed file, test/build/typecheck summary, answer error, or unanswered request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkEvidence {
    pub id: String,
    pub kind: EvidenceKind,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub removed: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed: Option<bool>,
}

/// Four independent evidence lists; the recap counts their capped rows, not raw activity totals.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkRecap {
    pub files: Vec<WorkEvidence>,
    pub tests: Vec<WorkEvidence>,
    pub issues: Vec<WorkEvidence>,
    pub pending: Vec<WorkEvidence>,
}

/// The turn this evidence belongs to, so links land on its own rows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ComposeRecap { pub turn_id: String, pub recap: WorkRecap }

/// One structured result line, retained for the output-facts model even though recap rows state their totals.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FactRow {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<f64>,
    pub text: String,
}

/// One value a parser read and the evidence line it came from; not a decision.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolCandidate {
    pub key: String,
    pub value: Value,
    pub source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence: Option<String>,
}

/// Facts claimed from a settled call's output (`ToolFacts`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolFacts {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    pub facts: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failed: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rows: Option<Vec<FactRow>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub candidates: Option<Vec<ToolCandidate>>,
}

fn facts(kind: &str, values: Vec<String>, error: Option<String>, failed: bool, rows: Option<Vec<FactRow>>, candidates: Vec<ToolCandidate>) -> ToolFacts {
    ToolFacts { kind: Some(kind.into()), facts: values, error, failed: failed.then_some(true), rows, candidates: (!candidates.is_empty()).then_some(candidates) }
}

fn none() -> ToolFacts { ToolFacts::default() }
fn plural(n: f64, word: &str) -> String { format!("{} {}{}", crate::words::js_number_to_string(n), word, if n == 1.0 { "" } else { "s" }) }
fn cut(text: &str, max: usize) -> String {
    let trimmed = crate::strings::trim_js(text);
    if trimmed.encode_utf16().count() > max { format!("{}…", crate::strings::utf16_slice(trimmed, 0, max - 1)) } else { trimmed.into() }
}
fn collapse(text: &str) -> String { text.split_whitespace().collect::<Vec<_>>().join(" ") }
fn candidate(key: &str, number: f64, evidence: &str) -> ToolCandidate {
    let evidence = (!crate::strings::trim_js(evidence).is_empty()).then(|| cut(evidence, 120));
    ToolCandidate { key: key.into(), value: number.into(), source: "sniffer".into(), evidence }
}
fn text_candidate(key: &str, value: String, evidence: &str) -> ToolCandidate {
    let evidence = (!crate::strings::trim_js(evidence).is_empty()).then(|| cut(evidence, 120));
    ToolCandidate { key: key.into(), value: Value::String(value), source: "sniffer".into(), evidence }
}

fn strip_ansi(output: &str) -> String {
    let mut out = String::with_capacity(output.len());
    let mut chars = output.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch != '\u{1b}' { out.push(ch); continue; }
        if chars.next() != Some('[') { continue; }
        for next in chars.by_ref() {
            if next.is_ascii_alphabetic() { break; }
            // All CSI parameters in the source pattern have the same conservative character boundary.
            if !matches!(next, '0'..='9' | ';' | '?') { break; }
        }
    }
    out
}

/// A call's arguments as an object; empty when they do not parse (`toolArgs`).
pub fn tool_args(raw: &str) -> BTreeMap<String, Value> {
    serde_json::from_str::<Value>(raw).ok().and_then(|value| value.as_object().cloned()).map(|object| object.into_iter().collect()).unwrap_or_default()
}

fn count(line: &str, word: &str) -> f64 {
    let singular = word.strip_suffix('?').unwrap_or(word);
    let suffix = if word.ends_with('?') { "s" } else { "" };
    for suffix in ["", suffix] {
        let word = format!("{singular}{suffix}");
        let needle = format!(" {word}");
        for (position, _) in line.match_indices(&needle) {
            let before = &line[..position];
            let digits_start = before.rfind(|c: char| !c.is_ascii_digit()).map_or(0, |at| at + before[at..].chars().next().map_or(1, char::len_utf8));
            let number = &before[digits_start..];
            if number.is_empty() || number.parse::<f64>().is_err() { continue; }
            let after = &line[position + needle.len()..];
            // The source pattern is `(\d+) ${word}\b`: no ASCII word character may continue it.
            if after.chars().next().is_some_and(|ch| ch.is_ascii_alphanumeric() || ch == '_') { continue; }
            if let Ok(value) = number.parse::<f64>() { return value; }
        }
    }
    0.0
}

fn tally(passed: f64, failed: f64, skipped: f64) -> Vec<String> {
    [ (passed, "passed"), (failed, "failed"), (skipped, "skipped") ].into_iter().filter(|(n, _)| *n > 0.0).map(|(n, word)| format!("{} {word}", crate::words::js_number_to_string(n))).collect()
}
fn js_summary(line: &str) -> bool {
    let Some(rest) = crate::strings::trim_js_start(line).strip_prefix("Tests") else { return false };
    let Some(rest) = rest.strip_prefix(':').or(Some(rest)) else { return false };
    if !rest.starts_with(char::is_whitespace) { return false; }
    let rest = crate::strings::trim_js_end(rest);
    if let Some(prefix) = rest.strip_suffix(" total") {
        return crate::strings::trim_js_end(prefix).ends_with(|c: char| c.is_ascii_digit());
    }
    let Some(open) = rest.rfind('(') else { return false };
    let Some(close) = rest.rfind(')') else { return false };
    close == rest.len() - 1 && close > open + 1 && rest[open + 1..close].chars().all(|c| c.is_ascii_digit())
}

fn js_tests(lines: &[&str]) -> Option<ToolFacts> {
    let summary = lines.iter().find(|line| js_summary(line))?;
    let passed = count(summary, "passed");
    let failed = count(summary, "failed");
    let skipped = count(summary, "skipped") + count(summary, "todo");
    if passed + failed + skipped == 0.0 { return None; }
    let mut found = Vec::new();
    for (value, key) in [(passed, "passed"), (failed, "failed"), (skipped, "skipped")] {
        if value > 0.0 { found.push(candidate(key, value, summary)); }
    }
    if let Some(time) = lines.iter().find(|line| {
        crate::strings::trim_js_start(line).strip_prefix("Time:").is_some_and(|rest| rest.starts_with(char::is_whitespace) && crate::strings::trim_js_start(rest).starts_with(|c: char| c.is_ascii_digit()))
    }) {
        let clock = crate::strings::trim_js(time).strip_prefix("Time:").unwrap_or("").trim();
        let digits = clock.chars().take_while(|c| c.is_ascii_digit() || *c == '.').count();
        let number = clock[..digits].trim();
        let unit = clock[digits..].trim();
        let ms = match unit { "ms" => number.parse::<f64>().ok(), "s" => number.parse::<f64>().ok().map(|n| n * 1000.0), "m" => number.parse::<f64>().ok().map(|n| n * 60_000.0), _ => None };
        if let Some(ms) = ms { found.push(candidate("duration_ms", ms, time)); }
    }
    let mut error = None;
    for line in lines {
        let trimmed = crate::strings::trim_js(line);
        let vitest = trimmed.strip_prefix("FAIL ").and_then(|rest| rest.find(" > ").map(|at| &rest[at + 3..]));
        let jest = trimmed.strip_prefix("● ").map(str::trim);
        let name = vitest.map(|name| name.rsplit(" > ").next().unwrap_or(name)).or_else(|| jest.map(|name| name.rsplit(" › ").next().unwrap_or(name)));
        if let Some(name) = name {
            if !name.starts_with("Console") || name.chars().nth(7).is_some_and(|c| c.is_ascii_alphanumeric() || c == '_') {
                error = Some(cut(name, 140));
                found.push(text_candidate("failing_test", error.clone().unwrap(), line));
                break;
            }
        }
    }
    Some(facts("test", tally(passed, failed, skipped), error, failed > 0.0, None, found))
}

fn summary_ms(line: &str) -> Option<f64> {
    let text = crate::strings::trim_js(line);
    let token = text.strip_suffix(')').and_then(|before| before.rfind('(').map(|open| &before[open + 1..])).unwrap_or(text);
    let numeric_end = token.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(token.len());
    if numeric_end == 0 || !token[..numeric_end].chars().any(|c| c.is_ascii_digit()) { return None; }
    let unit_start = token[numeric_end..].find(|c: char| c.is_alphabetic())?;
    let number = &token[..numeric_end];
    let unit = &token[numeric_end + unit_start..];
    if number.split('.').count() > 2 || number.starts_with('.') || number.ends_with('.') { return None; }
    let n = number.parse::<f64>().ok()?;
    match unit { "ms" => Some(n), "s" => Some(n * 1000.0), "m" => Some(n * 60_000.0), _ => None }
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
    let running = lines.iter().find(|line| {
        let text = crate::strings::trim_js_start(line);
        let Some(rest) = text.strip_prefix("Running ") else { return false };
        rest.chars().take_while(|c| c.is_ascii_digit()).count() > 0 && rest[rest.chars().take_while(|c| c.is_ascii_digit()).count()..].starts_with(" test") && rest.contains(" using")
    });
    for line in lines.iter().skip(lines.len().saturating_sub(40)) {
        let text = crate::strings::trim_js(line);
        let Some(split) = text.find(' ') else { continue };
        if text[..split].is_empty() || !text[..split].chars().all(|c| c.is_ascii_digit()) { continue; }
        let rest = text[split + 1..].trim_start();
        let Some(word) = rest.split_whitespace().next() else { continue };
        if !matches!(word, "passed" | "failed" | "flaky" | "skipped") { continue; }
        let suffix = &rest[word.len()..];
        if !(suffix.trim().is_empty() || suffix.trim().starts_with('(') && suffix.trim().ends_with(')')) { continue; }
        let n: f64 = text[..split].parse().ok()?;
        claimed += 1;
        match word { "passed" => passed += n, "failed" => failed += n, "skipped" => skipped += n, _ => flaky += n }
        if n > 0.0 { found.push(candidate(word, n, line)); }
        if duration.is_none() { duration = summary_ms(text); if duration.is_some() { duration_line = Some(*line); } }
    }
    if claimed == 0 { return None; }
    let duration = duration?;
    found.push(text_candidate("runner", "playwright".into(), running.copied().unwrap_or("")));
    if let Some(line) = duration_line { found.push(candidate("duration_ms", duration, line)); }
    let mut error = None;
    for line in lines {
        let trimmed = crate::strings::trim_js(line);
        if let Some(rest) = trimmed.split_once(") ").map(|(_, rest)| rest) {
            let numbered = trimmed.split_once(')').is_some_and(|(n, _)| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()));
            if let Some((_, name)) = numbered.then_some(rest).and_then(|rest| rest.rsplit_once(" › ")) {
                let name = name.trim().trim_end_matches('─').trim_end();
                error.get_or_insert_with(|| cut(name, 140));
                if found.iter().filter(|candidate| candidate.key == "failing_test").count() < 20 { found.push(text_candidate("failing_test", cut(name, 140), line)); }
            }
        }
        if (line.starts_with(|c: char| c.is_whitespace()) && crate::strings::trim_js_start(line).strip_prefix("Error: ").is_some_and(|error| error.starts_with(|c: char| !c.is_whitespace())))
            && found.iter().filter(|candidate| candidate.key == "error_line").count() < 20 {
            found.push(text_candidate("error_line", cut(crate::strings::trim_js(line), 140), line));
        }
    }
    let mut values = tally(passed, failed, skipped);
    if flaky > 0.0 { values.push(format!("{} flaky", crate::words::js_number_to_string(flaky))); }
    Some(facts("test", values, error, failed > 0.0, None, found))
}

fn pytest(lines: &[&str]) -> Option<ToolFacts> {
    let summary = lines.iter().rev().find(|line| {
        let text = crate::strings::trim_js(line);
        let stripped = text.trim_matches('=');
        if !text.starts_with('=') || !text.ends_with('=') || !stripped.starts_with(' ') || !stripped.ends_with(' ') { return false; }
        let Some(at) = text.rfind(" in ") else { return false };
        let rest = text[at + 4..].trim_end_matches('=').trim_end();
        if rest.is_empty() { return false; }
        let (seconds, extra) = rest.split_once(' ').map_or((rest, ""), |split| split);
        !seconds.is_empty() && seconds.ends_with('s') && seconds[..seconds.len() - 1].chars().all(|c| c.is_ascii_digit() || c == '.') && (extra.is_empty() || extra.starts_with('(') && extra.ends_with(')'))
    })?;
    let passed = count(summary, "passed");
    let failed = count(summary, "failed") + count(summary, "error") + count(summary, "errors");
    let skipped = count(summary, "skipped");
    if passed + failed + skipped == 0.0 { return None; }
    let mut found = vec![text_candidate("runner", "pytest".into(), summary)];
    for (n, key) in [(passed, "passed"), (failed, "failed"), (skipped, "skipped")] { if n > 0.0 { found.push(candidate(key, n, summary)); } }
    let failure = lines.iter().find(|line| line.starts_with("FAILED ") || line.starts_with("ERROR ")).map(|line| line.split_once(' ').map_or(*line, |(_, rest)| rest)).map(|line| cut(line, 140));
    if let Some(failure) = &failure { found.push(text_candidate("failing_test", failure.clone(), lines.iter().find(|line| line.starts_with("FAILED ") || line.starts_with("ERROR ")).unwrap())); }
    Some(facts("test", tally(passed, failed, skipped), failure, failed > 0.0, None, found))
}

fn cargo_or_go(lines: &[&str]) -> Option<ToolFacts> {
    let results: Vec<&&str> = lines.iter().filter(|line| line.starts_with("test result: ok.") || line.starts_with("test result: FAILED.")).collect();
    if !results.is_empty() {
        let passed = results.iter().map(|line| count(line, "passed")).sum();
        let failed = results.iter().map(|line| count(line, "failed")).sum();
        let ignored = results.iter().map(|line| count(line, "ignored")).sum();
        let failure = lines.iter().find(|line| line.starts_with("test ") && line.ends_with(" ... FAILED"));
        let error = failure.map(|line| cut(line.trim_start_matches("test ").trim_end_matches(" ... FAILED"), 140));
        let last = results[results.len() - 1];
        let mut found = vec![text_candidate("runner", "cargo".into(), last), candidate("binaries", results.len() as f64, last)];
        for (n, key) in [(passed, "passed"), (failed, "failed"), (ignored, "ignored")] { if n > 0.0 { found.push(candidate(key, n, last)); } }
        if let Some(error) = &error { found.push(text_candidate("failing_test", error.clone(), failure.unwrap())); }
        return Some(facts("test", tally(passed, failed, ignored), error, failed > 0.0, None, found));
    }
    let verbose: Vec<&&str> = lines.iter().filter(|line| crate::strings::trim_js_start(line).starts_with("--- PASS:") || crate::strings::trim_js_start(line).starts_with("--- FAIL:")).collect();
    let packages: Vec<&&str> = lines.iter().filter(|line| {
        let mut words = line.split_whitespace();
        let status = words.next().unwrap_or("");
        let package = words.next().unwrap_or("");
        let time = words.next().unwrap_or("");
        matches!(status, "ok" | "FAIL") && !package.is_empty() && words.next().is_none() && (time == "(cached)" || !time.is_empty() && time.ends_with('s') && time[..time.len() - 1].chars().all(|c| c.is_ascii_digit() || c == '.'))
    }).collect();
    if verbose.is_empty() && packages.is_empty() { return None; }
    let failure = lines.iter().find(|line| crate::strings::trim_js_start(line).starts_with("--- FAIL: ") && crate::strings::trim_js_start(line)[10..].starts_with(|c: char| !c.is_whitespace()));
    let error = failure.map(|line| cut(crate::strings::trim_js_start(line).trim_start_matches("--- FAIL: ").split_whitespace().next().unwrap_or(""), 140));
    if !verbose.is_empty() {
        let failed = verbose.iter().filter(|line| line.contains("--- FAIL:")).count() as f64;
        let mut found = vec![text_candidate("runner", "go".into(), verbose[0]), candidate("passed", verbose.len() as f64 - failed, verbose[0]), candidate("failed", failed, verbose[0])];
        if let Some(error) = &error { found.push(text_candidate("failing_test", error.clone(), failure.unwrap())); }
        return Some(facts("test", tally(verbose.len() as f64 - failed, failed, 0.0), error, failed > 0.0, None, found));
    }
    let failed = packages.iter().filter(|line| line.starts_with("FAIL")).count() as f64;
    let ok = packages.len() as f64 - failed;
    let mut found = vec![text_candidate("runner", "go".into(), packages[0]), candidate("passed", ok, packages[0]), candidate("failed", failed, packages[0])];
    if let Some(error) = &error { found.push(text_candidate("failing_test", error.clone(), failure.unwrap())); }
    let mut values = Vec::new();
    if ok > 0.0 { values.push(format!("{} ok", plural(ok, "package"))); }
    values.extend(tally(0.0, failed, 0.0));
    Some(facts("test", values, error, failed > 0.0, None, found))
}

fn compiler(lines: &[&str]) -> Option<ToolFacts> {
    let mut rows = Vec::new();
    let mut file_names = HashSet::new();
    let mut errors = 0.0;
    for line in lines {
        let (file, number, message) = if let Some(open) = line.find('(') {
            let file = &line[..open];
            let tail = &line[open + 1..];
            let Some((number, tail)) = tail.split_once(',') else { continue };
            let Some((column, tail)) = tail.split_once("): error ") else { continue };
            if file.is_empty() || file.trim() != file || column.is_empty() || column.chars().any(|c| !c.is_ascii_digit()) || number.is_empty() || number.chars().any(|c| !c.is_ascii_digit()) { continue; }
            (file, number, tail)
        } else if line.contains(" - error ") {
            let Some((before, message)) = line.rsplit_once(" - error ") else { continue };
            let mut parts = before.rsplitn(3, ':');
            let column = parts.next().unwrap_or("");
            let number = parts.next().unwrap_or("");
            let file = parts.next().unwrap_or("");
            if file.is_empty() || file.trim() != file || column.is_empty() || column.chars().any(|c| !c.is_ascii_digit()) || number.is_empty() || number.chars().any(|c| !c.is_ascii_digit()) { continue; }
            (file, number, message)
        } else { continue };
        let Some((code, message)) = message.split_once(": ") else { continue };
        if !code.starts_with("TS") || code.len() < 3 || !code[2..].chars().all(|c| c.is_ascii_digit()) { continue; }
        errors += 1.0;
        file_names.insert(file.to_string());
        if rows.len() < MAX_ROWS {
            rows.push(FactRow { file: Some(file.into()), line: number.parse::<f64>().ok(), text: format!("{code}: {message}") });
        }
    }
    if errors > 0.0 {
        let first = rows.first();
        let source = lines.iter().find(|line| line.contains("error TS")).copied().unwrap_or("");
        let mut found = vec![candidate("errors", errors, source), candidate("files", file_names.len() as f64, source)];
        let error = first.and_then(|row| row.file.as_ref().map(|file| cut(&format!("{file}:{}: {}", row.line.unwrap_or(0.0), row.text), 140)));
        if let Some(error) = &error { found.push(text_candidate("error_line", error.clone(), source)); }
        return Some(facts("typecheck", vec![format!("{} in {}", plural(errors, "error"), plural(file_names.len() as f64, "file"))], error, true, Some(rows), found));
    }
    let problems = lines.iter().find(|line| crate::strings::trim_js_start(line).strip_prefix("✖ ").is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()) && line.contains(" problem")));
    let problems = problems?;
    let e = count(problems, "error") + count(problems, "errors");
    let w = count(problems, "warning") + count(problems, "warnings");
    let mut file = String::new();
    let mut first = None;
    for line in lines {
        let text = crate::strings::trim_js(line);
        if text.starts_with('/') && !text.contains(' ') && text.rsplit_once('.').is_some_and(|(_, extension)| !extension.is_empty() && extension.chars().all(|c| c.is_ascii_alphabetic())) { file = text.into(); }
        let words: Vec<&str> = text.split_whitespace().collect();
        if words.len() >= 4 && words[0].split_once(':').is_some_and(|(line, column)| line.chars().all(|c| c.is_ascii_digit()) && column.chars().all(|c| c.is_ascii_digit())) && words[1] == "error" && first.is_none() {
            // Stylish keeps two spaces before the rule. Trimming first does not destroy that gap.
            let prefix = line.find(words[0]).unwrap_or(0);
            let after_position = text[prefix..].split_once("  ").map(|(_, rest)| prefix + text[prefix..].len() - rest.len());
            let Some(at) = after_position else { continue };
            let body = text[at..].trim_start();
            let Some(rest) = body.strip_prefix("error") else { continue };
            let Some(rest) = rest.strip_prefix("  ") else { continue };
            let Some((message, rule)) = rest.rsplit_once("  ") else { continue };
            if !message.trim().is_empty() && !rule.trim().is_empty() {
                first = Some(cut(&format!("{file}:{}: {}", words[0].split_once(':').unwrap_or((words[0], "")).0, message.trim()), 140));
            }
        }
    }
    let mut values = Vec::new();
    if e > 0.0 { values.push(plural(e, "error")); }
    if w > 0.0 { values.push(plural(w, "warning")); }
    let mut found = Vec::new();
    if e > 0.0 { found.push(candidate("errors", e, problems)); }
    if w > 0.0 { found.push(candidate("warnings", w, problems)); }
    if let Some(first) = &first { found.push(text_candidate("error_line", first.clone(), problems)); }
    Some(facts("build", values, first, e > 0.0, None, found))
}

fn grep_hit(line: &str) -> Option<(&str, &str, &str)> {
    let (file, rest) = line.split_once(':')?;
    if file.is_empty() || file.contains(" - ") || file.ends_with(char::is_whitespace) { return None; }
    let digits = rest.chars().take_while(|c| c.is_ascii_digit()).count();
    if digits == 0 { return None; }
    let (_, after_line) = rest.split_at(digits);
    let after_col = after_line.strip_prefix(':').and_then(|rest| {
        let digits = rest.chars().take_while(|c| c.is_ascii_digit()).count();
        (digits > 0).then(|| &rest[digits..])
    });
    let text = match (after_line.starts_with(':'), after_col) {
        (_, Some(text)) => text.strip_prefix(':')?,
        (true, None) => &after_line[1..],
        _ => return None,
    };
    Some((file, &rest[..digits], text))
}
fn grep_hits(lines: &[&str]) -> Option<ToolFacts> {
    let shaped: Vec<&&str> = lines.iter().filter(|line| !crate::strings::trim_js(line).is_empty()).collect();
    if shaped.is_empty() { return None; }
    let mut hits = Vec::new();
    let mut files = HashSet::new();
    let mut matched = 0;
    for line in &shaped {
        if let Some((file, number, text)) = grep_hit(line) {
            matched += 1;
            files.insert(file.to_string());
            if hits.len() < MAX_ROWS { hits.push(FactRow { file: Some(file.into()), line: number.parse().ok(), text: crate::strings::trim_js(text).into() }); }
        }
    }
    if matched == 0 || (matched as f64) < shaped.len() as f64 * 0.8 { return None; }
    let found = vec![candidate("results", matched as f64, shaped[0]), candidate("files", files.len() as f64, shaped[0])];
    Some(facts("search", vec![format!("{} in {}", plural(matched as f64, "result"), plural(files.len() as f64, "file"))], None, false, Some(hits), found))
}

fn git_status_command(command: &str) -> bool {
    command == "git" || command.starts_with("git status") || command.split_whitespace().collect::<Vec<_>>().windows(3).any(|words| words[0] == "git" && words[1].starts_with('-') && words[2] == "status")
}

fn git(lines: &[&str], command: &str) -> Option<ToolFacts> {
    let stat = lines.iter().rev().find(|line| {
        let text = crate::strings::trim_js(line);
        let Some((files, rest)) = text.split_once(' ') else { return false };
        if files.is_empty() || files.chars().any(|c| !c.is_ascii_digit()) { return false; }
        let Some(rest) = rest.strip_prefix("file") else { return false };
        let Some(rest) = rest.strip_prefix('s').or(Some(rest)) else { return false };
        let Some(mut rest) = rest.strip_prefix(" changed") else { return false };
        for (plural, sign) in [("insertion", "(+)"), ("deletion", "(-)")] {
            if rest.is_empty() { break; }
            let Some(tail) = rest.strip_prefix(", ") else { return false };
            let Some((count, tail)) = tail.split_once(' ') else { return false };
            if count.chars().any(|c| !c.is_ascii_digit()) { return false; }
            let Some(tail) = tail.strip_prefix(plural) else { return false };
            let Some(tail) = tail.strip_prefix('s').or(Some(tail)) else { return false };
            let Some(tail) = tail.strip_prefix(sign) else { return false };
            rest = tail;
            if rest.is_empty() { break; }
        }
        rest.is_empty()
    });
    if let Some(stat) = stat {
        let files = count(stat, "file") + count(stat, "files");
        let added = count(stat, "insertion") + count(stat, "insertions");
        let removed = count(stat, "deletion") + count(stat, "deletions");
        let mut values = vec![plural(files, "file")];
        let change = [ (added > 0.0).then(|| format!("+{}", crate::words::js_number_to_string(added))), (removed > 0.0).then(|| format!("−{}", crate::words::js_number_to_string(removed))) ].into_iter().flatten().collect::<Vec<_>>().join(" ");
        if !change.is_empty() { values.push(change); }
        let rows: Vec<FactRow> = lines.iter().filter_map(|line| {
            let (file, rest) = line.split_once('|')?;
            let file = crate::strings::trim_js(file);
            if file.is_empty() || rest.trim_start().chars().take_while(|c| c.is_ascii_digit()).count() == 0 { return None; }
            Some(FactRow { file: Some(file.into()), line: None, text: crate::strings::trim_js(line).into() })
        }).take(MAX_ROWS).collect();
        let found = vec![candidate("files", files, stat), candidate("insertions", added, stat), candidate("deletions", removed, stat)];
        return Some(facts("git", values, None, false, Some(rows), found));
    }
    if !git_status_command(command) { return None; }
    let short: Vec<&&str> = lines.iter().filter(|line| !crate::strings::trim_js(line).is_empty()).collect();
    let mut changed = 0.0;
    let mut added = 0.0;
    let mut rows = Vec::new();
    if !short.is_empty() && short.iter().all(|line| {
        line.as_bytes().get(2) == Some(&b' ') && line[..2].chars().all(|c| matches!(c, ' ' | 'M' | 'A' | 'D' | 'R' | 'C' | 'U' | '?' | '!')) && line.len() > 3 && !line[3..].starts_with(char::is_whitespace) || line.starts_with("## ")
    }) {
        for line in &short {
            if line.starts_with("##") { continue; }
            let code = line.get(..2).unwrap_or("");
            if code == "??" || code.contains('A') { added += 1.0; } else { changed += 1.0; }
            if rows.len() < MAX_ROWS { rows.push(FactRow { file: line.get(3..).map(str::to_string), line: None, text: (*line).to_string() }); }
        }
    } else if lines.iter().any(|line| line.starts_with("On branch ") || line.starts_with("HEAD detached")) {
        let mut untracked = false;
        for line in lines {
            if line.starts_with("Untracked files:") { untracked = true; }
            else if line.starts_with(|c: char| !c.is_whitespace()) && !line.starts_with('(') { untracked = false; }
            let Some(rest) = line.strip_prefix('\t') else { continue };
            if let Some((kind, file)) = rest.split_once(':') {
                let changed_path = matches!(kind, "modified" | "deleted" | "renamed" | "new file" | "typechange")
                    && file.starts_with(char::is_whitespace) && !crate::strings::trim_js_start(file).is_empty() && !file.contains(')');
                if changed_path {
                    if kind == "new file" { added += 1.0; } else { changed += 1.0; }
                    if rows.len() < MAX_ROWS { rows.push(FactRow { file: Some(crate::strings::trim_js_start(file).into()), line: None, text: crate::strings::trim_js(line).into() }); }
                }
            }
            if untracked && !rest.split_whitespace().next().unwrap_or("").is_empty() && !rest.contains(char::is_whitespace) {
                added += 1.0;
                if rows.len() < MAX_ROWS { rows.push(FactRow { file: Some(rest.into()), line: None, text: crate::strings::trim_js(line).into() }); }
            }
        }
        if changed + added == 0.0 { return Some(facts("git", vec!["clean".into()], None, false, None, vec![])); }
    } else { return None; }
    if changed + added == 0.0 { return None; }
    let mut found = Vec::new();
    if changed > 0.0 { found.push(candidate("changed", changed, short.first().copied().unwrap_or(&""))); }
    if added > 0.0 { found.push(candidate("new", added, short.first().copied().unwrap_or(&""))); }
    let values = [ (changed > 0.0).then(|| format!("{} changed", crate::words::js_number_to_string(changed))), (added > 0.0).then(|| format!("{} new", crate::words::js_number_to_string(added))) ].into_iter().flatten().collect();
    Some(facts("git", values, None, false, Some(rows), found))
}

fn gh_pr(lines: &[&str], command: &str) -> Option<ToolFacts> {
    let words: Vec<&str> = command.split_whitespace().collect();
    if !words.windows(3).any(|window| window == ["gh", "pr", "create"]) { return None; }
    let url = lines.iter().find_map(|line| {
        let text = crate::strings::trim_js(line);
        let valid = (text.starts_with("https://") || text.starts_with("http://")) && !text.contains(char::is_whitespace);
        let (prefix, number) = text.rsplit_once("/pull/")?;
        (valid && !prefix.is_empty() && number.parse::<u64>().is_ok()).then_some((text, number.parse::<u64>().ok()?))
    })?;
    Some(facts("git", vec![format!("opened #{}", url.1)], None, false, None, vec![text_candidate("pr_url", url.0.into(), url.0), candidate("pr_number", url.1 as f64, url.0)]))
}

fn install(lines: &[&str]) -> Option<ToolFacts> {
    for line in lines {
        if let Some(packages) = line.strip_prefix("Successfully installed ") {
            let count = packages.split_whitespace().count() as f64;
            return Some(facts("install", vec![format!("installed {}", plural(count, "package"))], None, false, None, vec![candidate("packages_added", count, line)]));
        }
        let npm = ["added", "removed", "changed"].into_iter().find(|word| {
            line.strip_prefix(&format!("{word} ")).is_some_and(|rest| rest.chars().take_while(|c| c.is_ascii_digit()).count() > 0 && rest[rest.chars().take_while(|c| c.is_ascii_digit()).count()..].starts_with(" package"))
        });
        if npm.is_some() {
            let mut values = Vec::new();
            let mut found = Vec::new();
            for (word, key) in [("added", "packages_added"), ("removed", "packages_removed"), ("changed", "packages_changed")] {
                if let Some(at) = line.find(&format!("{word} ")) {
                    let rest = &line[at + word.len() + 1..];
                    let digits = rest.chars().take_while(|c| c.is_ascii_digit()).count();
                    if digits > 0 && rest[digits..].starts_with(" package") {
                        let value: f64 = rest[..digits].parse().ok()?;
                        values.push(format!("{word} {}", plural(value, "package")));
                        found.push(candidate(key, value, line));
                    }
                }
            }
            if let Some(at) = line.find("audited ") {
                let value = line[at + 8..].split_whitespace().next().and_then(|n| n.parse::<f64>().ok());
                if let Some(value) = value { found.push(candidate("audited", value, line)); }
            }
            if let Some(at) = line.rfind(" in ") {
                let duration = &line[at + 4..];
                let digits = duration.chars().take_while(|c| c.is_ascii_digit() || *c == '.').count();
                if digits > 0 && duration.chars().nth(digits).is_some_and(|c| matches!(c, 'm' | 's')) {
                    if let Some(ms) = summary_ms(&duration) { found.push(candidate("duration_ms", ms, line)); }
                }
            }
            if let Some(line) = lines.iter().find(|line| line.strip_prefix("found ").is_some_and(|rest| rest.chars().take_while(|c| c.is_ascii_digit()).count() > 0 && rest.contains(" vulnerabilit"))) {
                let n = line.split_whitespace().nth(1).and_then(|n| n.parse::<f64>().ok()).unwrap_or(0.0);
                found.push(candidate("vulnerabilities", n, line));
            }
            return Some(facts("install", values, None, false, None, found));
        }
        if line.starts_with("up to date, audited ") {
            let mut found = Vec::new();
            if let Some(n) = line.strip_prefix("up to date, audited ").and_then(|rest| rest.split_whitespace().next()).and_then(|n| n.parse::<f64>().ok()) { found.push(candidate("audited", n, line)); }
            return Some(facts("install", vec!["up to date".into()], None, false, None, found));
        }
        if let Some(rest) = line.strip_prefix("Packages: +") {
            let digits = rest.chars().take_while(|c| c.is_ascii_digit()).count();
            if digits > 0 { let n: f64 = rest[..digits].parse().ok()?; return Some(facts("install", vec![format!("added {}", plural(n, "package"))], None, false, None, vec![candidate("packages_added", n, line)])); }
        }
    }
    None
}

fn json_fact(output: &str) -> Option<ToolFacts> {
    let text = crate::strings::trim_js(output);
    if !text.starts_with('[') || !text.ends_with(']') { return None; }
    let parsed: Value = serde_json::from_str(text).ok()?;
    let n = parsed.as_array()?.len() as f64;
    let value = if n == 0.0 { "no items".into() } else { plural(n, "item") };
    Some(facts("json", vec![value], None, false, None, vec![candidate("items", n, &crate::strings::utf16_slice(text, 0, 200))]))
}

fn npm_error(lines: &[&str]) -> Option<ToolFacts> {
    let line = lines.iter().rev().find(|line| crate::strings::trim_js(line).starts_with("npm ERR!"))?;
    let text = cut(&collapse(crate::strings::trim_js(line).strip_prefix("npm ERR!").unwrap_or("")), 140);
    if text.is_empty() { None } else { Some(ToolFacts { error: Some(text.clone()), candidates: Some(vec![text_candidate("error_line", text, line)]), ..none() }) }
}

/// What a finished call's output says, when a parser is sure of it (`toolFacts`). A running or empty call claims nothing.
pub fn tool_facts(item: &ToolItem) -> ToolFacts {
    if item.status == "running" || crate::strings::trim_js(&item.output).is_empty() { return none(); }
    let text = strip_ansi(&item.output);
    let raw: Vec<&str> = text.split('\n').collect();
    let lines: Vec<&str> = raw.iter().copied().take(MAX_LINES).collect();
    let tail: Vec<&str> = raw.iter().copied().skip(raw.len().saturating_sub(200)).collect();
    let seen: Vec<&str> = if item.truncated { lines.iter().copied().take(100).chain(tail).collect() } else { lines.clone() };
    let args = tool_args(&item.args);
    let command = args.get("command").or_else(|| args.get("cmd")).and_then(Value::as_str).unwrap_or("");
    if matches!(item.category.as_str(), "command" | "other" | "search") {
        if item.category != "search" {
            if let Some(found) = js_tests(&seen).or_else(|| playwright(&seen)).or_else(|| pytest(&seen)).or_else(|| cargo_or_go(&seen)).or_else(|| compiler(&seen)).or_else(|| git(&seen, command)).or_else(|| gh_pr(&seen, command)).or_else(|| install(&seen)) { return found; }
            if item.status == "error" { if let Some(found) = npm_error(&seen) { return found; } }
        }
        if !item.truncated {
            if let Some(found) = grep_hits(&lines).or_else(|| json_fact(&text)) {
                if item.category != "search" || matches!(found.kind.as_deref(), Some("search" | "json")) { return found; }
            }
        }
    }
    // What the optional model read in an output no parser here knows.
    crate::output_facts::decided_facts(item).map_or_else(none, |read| ToolFacts { kind: read.kind, facts: read.facts, error: read.error, failed: read.failed, ..none() })
}

fn first_line(text: &str) -> String {
    let first = text.split('\n').next().unwrap_or("");
    let cut = crate::strings::utf16_slice(crate::strings::trim_js(first), 0, 180);
    if cut.is_empty() { "The call could not complete".into() } else { cut }
}
fn exit_code(item: &ToolItem) -> Option<f64> {
    item.extra.get("exitCode").and_then(Value::as_f64).or_else(|| item.extra.get("facts").and_then(|facts| facts.get("exitCode")).and_then(Value::as_f64))
}

/// What the newest turn's settled calls were read as. Reading an output is a dozen parsers over up to 16 KB, a run makes
/// hundreds of calls, and only the latest of them is new when the recap is wanted again. A call is known again by
/// everything its reading depends on, compared whole: that is far cheaper than parsing, and a changed output is never
/// answered with the old facts. It holds one turn's calls and forgets the rest on the next reading.
#[derive(Debug, Default)]
pub struct FactsMemory { calls: HashMap<String, ReadCall>, #[cfg(test)] parsed: usize }

#[derive(Debug)]
struct ReadCall { status: String, category: String, truncated: bool, args: String, output: String, facts: ToolFacts }

impl ReadCall {
    fn is(&self, item: &ToolItem) -> bool {
        self.truncated == item.truncated && self.status == item.status && self.category == item.category && self.args == item.args && self.output == item.output
    }
}

impl FactsMemory {
    /// Each call's facts, in order. A call that is running or said nothing costs nothing to read, so it is not kept.
    fn read(&mut self, items: &[&ToolItem]) -> Vec<ToolFacts> {
        let mut earlier = std::mem::take(&mut self.calls);
        items.iter().map(|item| {
            if item.status == "running" || item.output.is_empty() { return none(); }
            let call = earlier.remove(&item.id).filter(|call| call.is(item)).unwrap_or_else(|| {
                #[cfg(test)] { self.parsed += 1; }
                // The recap words a call's kind, facts and failure; the values proposed beside them are not its to keep.
                let facts = ToolFacts { rows: None, candidates: None, ..tool_facts(item) };
                ReadCall { status: item.status.clone(), category: item.category.clone(), truncated: item.truncated, args: item.args.clone(), output: item.output.clone(), facts }
            });
            let facts = call.facts.clone();
            self.calls.insert(item.id.clone(), call);
            facts
        }).collect()
    }
}

/// The evidence one turn carries, or null below its quiet-file threshold (`recapOf`).
pub fn recap_of(turn: &Turn, workspace: &str, memory: &mut FactsMemory) -> Option<WorkRecap> {
    let items: Vec<&ToolItem> = turn.process.iter().chain(turn.work_after.iter()).filter_map(|item| match item { ChatItem::Tool(item) => Some(item), _ => None }).collect();
    let mut owner = HashMap::new();
    for item in &items { for path in &item.paths { owner.insert(relative_path(path, workspace).into_owned(), item.id.clone()); } }
    let mut file_rows = Vec::new();
    for path in &turn.changed_files {
        let rel = relative_path(path, workspace).into_owned();
        let lines = turn.changed_lines.get(path).or_else(|| turn.changed_lines.get(&rel));
        file_rows.push(WorkEvidence { id: format!("file:{rel}"), kind: EvidenceKind::Edit, label: rel.clone(), item_id: owner.get(&rel).or_else(|| owner.get(path)).cloned(), path: Some(rel), added: lines.map(|lines| lines.added), removed: lines.map(|lines| lines.removed), failed: None });
    }
    let mut tests = Vec::new();
    for (item, measured) in items.iter().zip(memory.read(&items)) {
        let Some(kind) = measured.kind.as_deref().filter(|kind| matches!(*kind, "test" | "build" | "typecheck")) else { continue };
        let totals = if !measured.facts.is_empty() { measured.facts.join(" · ") } else { format!("{kind}{}{}", if item.truncated { " · output truncated" } else { "" }, exit_code(item).map_or_else(String::new, |code| format!(" · exit {}", crate::words::js_number_to_string(code)))) };
        let label = if measured.failed == Some(true) && measured.error.is_some() { format!("{totals} · {}", first_line(&measured.error.unwrap())) } else { totals };
        tests.push(WorkEvidence { id: format!("facts:{}", item.id), kind: EvidenceKind::Test, label, item_id: Some(item.id.clone()), path: None, added: None, removed: None, failed: measured.failed });
    }
    let mut issues = Vec::new();
    if let Some(error) = turn.answer.as_ref().and_then(|answer| answer.error.as_deref()).filter(|error| *error != "Stopped") {
        issues.push(WorkEvidence { id: format!("answer-error:{}", turn.answer.as_ref().unwrap().id), kind: EvidenceKind::Error, label: first_line(error), item_id: None, path: None, added: None, removed: None, failed: None });
    }
    for notice in &turn.errors {
        issues.push(WorkEvidence { id: format!("notice:{}", notice.id), kind: EvidenceKind::Error, label: first_line(&notice.text), item_id: None, path: None, added: None, removed: None, failed: None });
    }
    let pending: Vec<WorkEvidence> = turn.process.iter().chain(turn.work_after.iter()).filter_map(|item| match item {
        ChatItem::Request(item) if item.outcome.is_none() => Some(WorkEvidence {
            id: format!("ask:{}", item.id), kind: EvidenceKind::Waiting,
            label: { let label = crate::strings::utf16_slice(item.request.title.split('\n').next().unwrap_or(""), 0, 140); if label.is_empty() { "Needs your answer".into() } else { label } },
            item_id: Some(item.request.id.clone()), path: None, added: None, removed: None, failed: None,
        }),
        _ => None,
    }).collect();
    if file_rows.is_empty() && tests.is_empty() && issues.is_empty() && pending.is_empty() { return None; }
    if tests.is_empty() && issues.is_empty() && pending.is_empty() && file_rows.len() < FILE_THRESHOLD { return None; }
    let capped_tests = tests.iter().filter(|test| test.failed == Some(true)).chain(tests.iter().filter(|test| test.failed != Some(true))).take(MAX_TESTS).cloned().collect();
    Some(WorkRecap { files: file_rows.into_iter().take(MAX_FILES).collect(), tests: capped_tests, issues: issues.into_iter().take(MAX_ISSUES).collect(), pending: pending.into_iter().take(MAX_PENDING).collect() })
}

/// The composer only has room for the newest turn's evidence (`buildComposerRecap`).
pub fn build_composer_recap(turns: &[Turn], workspace: &str, memory: &mut FactsMemory) -> Option<ComposeRecap> {
    let turn = turns.last()?;
    recap_of(turn, workspace, memory).map(|recap| ComposeRecap { turn_id: turn.id.clone(), recap })
}

/// The recap pill's short counts in display order (`recapCounts`).
pub fn recap_counts(recap: &WorkRecap) -> String {
    let mut bits = Vec::new();
    if !recap.files.is_empty() { bits.push(format!("{} {}", recap.files.len(), if recap.files.len() == 1 { "file" } else { "files" })); }
    if !recap.tests.is_empty() { bits.push(format!("{} {}", recap.tests.len(), if recap.tests.len() == 1 { "check" } else { "checks" })); }
    if !recap.issues.is_empty() { bits.push(format!("{} {}", recap.issues.len(), if recap.issues.len() == 1 { "issue" } else { "issues" })); }
    if !recap.pending.is_empty() { bits.push(format!("{} waiting", recap.pending.len())); }
    bits.join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::turns::{ChatStatus, build_turns};
    use serde_json::{Value, json};

    fn tool(id: &str, over: Value) -> ChatItem {
        let mut value = json!({ "kind": "tool", "id": id, "name": "command", "args": "", "status": "done", "output": "", "truncated": false, "category": "command", "summary": "", "paths": [] });
        value.as_object_mut().unwrap().extend(over.as_object().unwrap().clone());
        serde_json::from_value(value).unwrap()
    }
    fn object(value: Value) -> ToolItem { match tool("t", value) { ChatItem::Tool(tool) => tool, _ => unreachable!() } }
    fn turn_of(items: Vec<ChatItem>) -> Turn { build_turns(vec![serde_json::from_value(json!({"kind":"user","id":"u1","text":"go"})).unwrap()].into_iter().chain(items).collect(), ChatStatus::Idle, None).remove(0) }
    fn recap_of_items(workspace: &str, items: Vec<ChatItem>) -> Option<WorkRecap> { recap_of(&turn_of(items), workspace, &mut FactsMemory::default()) }

    #[test]
    fn a_settled_call_is_parsed_once_until_something_it_says_changes() {
        let mut memory = FactsMemory::default();
        let labels = |memory: &mut FactsMemory, items: Vec<ChatItem>| recap_of(&turn_of(items), "", memory).map(|recap| recap.tests.into_iter().map(|test| test.label).collect::<Vec<_>>()).unwrap_or_default();
        let passed = |id: &str, n: usize| tool(id, json!({ "output": format!("Tests  {n} passed ({n})") }));
        let first = labels(&mut memory, vec![passed("t1", 25), passed("t2", 3)]);
        assert_eq!((first.len(), memory.parsed), (2, 2));
        assert_eq!(labels(&mut memory, vec![passed("t1", 25), passed("t2", 3)]), first);
        assert_eq!(memory.parsed, 2, "nothing new, nothing parsed");
        assert_eq!(labels(&mut memory, vec![passed("t1", 25), passed("t2", 3), passed("t3", 7)]).len(), 3);
        assert_eq!(memory.parsed, 3, "only the call that arrived");
        // The same id and the same length, saying something else.
        let changed = labels(&mut memory, vec![passed("t1", 26), passed("t2", 3), passed("t3", 7)]);
        assert_eq!(changed, labels(&mut FactsMemory::default(), vec![passed("t1", 26), passed("t2", 3), passed("t3", 7)]));
        assert_ne!(changed[0], first[0]);
        assert_eq!(memory.parsed, 4);
        labels(&mut memory, vec![passed("t9", 1)]);
        assert_eq!(memory.calls.len(), 1, "a turn that is no longer the newest is forgotten");
    }

    #[test]
    fn collects_real_changed_file_counts_in_workspace_relative_form() {
        let recap = recap_of_items("/work", vec![
            tool("t1", json!({"category":"edit","name":"edit","paths":["/work/src/a.ts"],"diffStat":{"added":12,"removed":3}})),
            tool("t2", json!({"category":"edit","name":"edit","paths":["/work/src/b.ts"],"diffStat":{"added":1,"removed":7}})),
            tool("t3", json!({"category":"edit","name":"edit","paths":["/work/src/c.ts"],"diffStat":{"added":2,"removed":0}})),
        ]).unwrap();
        assert_eq!(recap.files.iter().map(|f| (f.label.clone(), f.added, f.removed)).collect::<Vec<_>>(), vec![("src/a.ts".into(),Some(12.0),Some(3.0)),("src/b.ts".into(),Some(1.0),Some(7.0)),("src/c.ts".into(),Some(2.0),Some(0.0))]);
    }

    #[test]
    fn links_each_file_to_its_tool_and_preserves_a_zero_count() {
        let recap = recap_of_items("/work", vec![
            tool("t1", json!({"category":"write","name":"write","paths":["/work/one.ts"],"diffStat":{"added":4,"removed":0}})),
            tool("t2", json!({"category":"edit","name":"edit","paths":["/work/two.ts"],"diffStat":{"added":1,"removed":2}})),
            tool("t3", json!({"category":"edit","name":"edit","paths":["/work/three.ts"],"diffStat":{"added":0,"removed":1}})),
        ]).unwrap();
        assert_eq!(recap.files.iter().map(|f| (f.item_id.clone(), f.path.clone(), f.added, f.removed)).collect::<Vec<_>>(), vec![(Some("t1".into()),Some("one.ts".into()),Some(4.0),Some(0.0)),(Some("t2".into()),Some("two.ts".into()),Some(1.0),Some(2.0)),(Some("t3".into()),Some("three.ts".into()),Some(0.0),Some(1.0))]);
    }

    #[test]
    fn reads_a_measured_test_failure_and_its_first_failing_test() {
        let recap = recap_of_items("", vec![tool("t1", json!({"output":"FAIL tests/unit/sum.test.ts > keeps the order of two lists\nAssertionError: expected [ 1, 2 ] to deeply equal [ 2, 1 ]\n\n Test Files  1 failed (1)\n      Tests  1 failed | 1 passed (2)\n"}))]).unwrap();
        assert_eq!(recap.tests.len(), 1);
        assert_eq!(recap.tests[0].item_id.as_deref(), Some("t1"));
        assert_eq!(recap.tests[0].failed, Some(true));
        assert_eq!(recap.tests[0].label, "1 passed · 1 failed · keeps the order of two lists");
    }

    #[test]
    fn a_truncated_summary_keeps_its_evidence_but_a_middle_log_is_not_one() {
        let recap = recap_of_items("", vec![tool("t1", json!({"truncated":true,"output":"Tests  1 failed | 25 passed (26)\n"}))]).unwrap();
        assert!(!recap.tests[0].label.contains("truncated"));
        assert_eq!(recap_of_items("", vec![tool("t2", json!({"truncated":true,"output":"middle of a log\n"}))]), None);
    }

    #[test]
    fn lists_a_failed_typecheck_once_as_a_check_not_an_issue() {
        let output = "src/app.ts(4,10): error TS2345: Argument of type 'string' is not assignable to parameter of type 'number'.\nFound 1 error in src/app.ts:4\n";
        let recap = recap_of_items("", vec![tool("t1", json!({"output":output}))]).unwrap();
        assert_eq!(recap.tests[0].label, "1 error in 1 file · src/app.ts:4: TS2345: Argument of type 'string' is not assignable to parameter of type 'number'.");
        assert!(recap.issues.is_empty());
        let both = recap_of_items("", vec![tool("t1", json!({"output":output})),tool("t2",json!({"status":"error"}))]).unwrap();
        assert_eq!(both.tests.len(),1);
        assert!(both.issues.is_empty());
    }

    #[test]
    fn plain_failed_calls_are_not_turn_errors() {
        assert_eq!(recap_of_items("", vec![tool("t1",json!({"status":"error"}))]), None);
        assert_eq!(recap_of_items("", vec![tool("t2",json!({"exitCode":1}))]), None);
        assert_eq!(recap_of_items("", vec![tool("t3",json!({"status":"error","output":"fatal: not a git repository\n"}))]), None);
    }

    #[test]
    fn carries_answer_and_notice_errors_without_a_tool_link() {
        let recap = recap_of_items("", vec![serde_json::from_value(json!({"kind":"assistant","id":"a1","text":"","thinking":"","streaming":false,"error":"Provider timed out\nafter 30s"})).unwrap(),serde_json::from_value(json!({"kind":"notice","id":"n1","level":"error","text":"stream dropped mid-run"})).unwrap()]).unwrap();
        assert_eq!(recap.issues.iter().map(|issue| (issue.label.clone(),issue.item_id.clone())).collect::<Vec<_>>(), vec![("Provider timed out".into(),None),("stream dropped mid-run".into(),None)]);
    }

    #[test]
    fn a_user_stop_is_not_an_error() {
        let stopped = serde_json::from_value(json!({"kind":"assistant","id":"a1","text":"Stopped","thinking":"","streaming":false,"error":"Stopped"})).unwrap();
        assert_eq!(recap_of_items("",vec![stopped]),None);
    }

    #[test]
    fn lists_unanswered_requests_by_native_id_and_omits_answered_ones() {
        let recap = recap_of_items("", vec![tool("t1",json!({})),serde_json::from_value(json!({"kind":"request","id":"r:perm-1","request":{"id":"perm-1","kind":"confirm","title":"Allow edit of src/a.ts?","createdAt":1000}})).unwrap()]).unwrap();
        assert_eq!(recap.pending.len(),1);
        assert_eq!(recap.pending[0].item_id.as_deref(),Some("perm-1"));
        let answered = serde_json::from_value(json!({"kind":"request","id":"r:perm-1","request":{"id":"perm-1","kind":"confirm","title":"Allow edit?","createdAt":1000},"outcome":"Approved"})).unwrap();
        assert_eq!(recap_of_items("",vec![answered]),None);
    }

    #[test]
    fn two_quiet_files_are_below_the_threshold_three_or_a_check_are_not() {
        let files = |count| (0..count).map(|i| tool(&format!("t{i}"),json!({"category":"edit","name":"edit","paths":[format!("/work/{i}.ts")],"diffStat":{"added":1,"removed":0}}))).collect();
        assert_eq!(recap_of_items("/work",files(2)),None);
        assert_eq!(recap_of_items("/work",files(3)).unwrap().files.len(),3);
        assert_eq!(recap_of_items("",vec![tool("t1",json!({"output":"Tests  25 passed (25)\n"}))]).unwrap().tests.len(),1);
        assert_eq!(recap_of_items("",vec![tool("t1",json!({"status":"error","output":"boom"}))]),None);
    }

    #[test]
    fn a_late_failed_check_survives_the_cap_and_greens_keep_their_order() {
        let mut many = (0..7).map(|i| tool(&format!("pass{i}"),json!({"output":"Tests  25 passed (25)\n"}))).collect::<Vec<_>>();
        many.push(tool("c",json!({"output":"FAIL tests/unit/sum.test.ts > keeps the order of two lists\n\n      Tests  1 failed | 1 passed (2)\n"})));
        many.push(tool("d",json!({"output":"Tests  30 passed (30)\n"})));
        let recap = recap_of_items("",many).unwrap();
        assert_eq!(recap.tests.len(),6);
        assert_eq!(recap.tests[0].item_id.as_deref(),Some("c"));
        assert_eq!(recap.tests[1..].iter().map(|test|test.item_id.as_deref()).collect::<Vec<_>>(),vec![Some("pass0"),Some("pass1"),Some("pass2"),Some("pass3"),Some("pass4")]);
    }

    #[test]
    fn no_evidence_is_null_and_lists_are_bounded() {
        assert_eq!(recap_of_items("",vec![tool("t1",json!({}))]),None);
        let recap = recap_of_items("",(0..12).map(|i|tool(&format!("t{i}"),json!({"output":"Tests  25 passed (25)\n"}))).collect()).unwrap();
        assert_eq!(recap.tests.len(),6);
    }

    #[test]
    fn counts_singular_and_plural_evidence() {
        let recap = recap_of_items("/work",vec![
            tool("t1",json!({"category":"edit","name":"edit","paths":["/work/a.ts"],"diffStat":{"added":1,"removed":0}})),
            tool("t2",json!({"category":"edit","name":"edit","paths":["/work/b.ts"],"diffStat":{"added":1,"removed":0}})),
            tool("t3",json!({"category":"edit","name":"edit","paths":["/work/c.ts"],"diffStat":{"added":1,"removed":0}})),
            tool("t4",json!({"output":"Tests  1 failed | 25 passed (26)\n"})),
            serde_json::from_value(json!({"kind":"assistant","id":"a5","text":"","thinking":"","streaming":false,"error":"Provider refused"})).unwrap(),
        ]).unwrap();
        assert_eq!(recap_counts(&recap),"3 files · 1 check · 1 issue");
        assert_eq!(build_composer_recap(&[turn_of(vec![tool("t1",json!({"output":"Tests  25 passed (25)\n"}))])],"",&mut FactsMemory::default()).unwrap().turn_id,"u1");
    }

    #[test]
    fn the_shared_fact_parsers_read_measured_results_only() {
        let cases = [
            ("Tests  24 passed (24)","test",vec!["24 passed"]),
            ("FAIL tests/a.ts > adds\nTests: 1 failed, 2 passed, 3 total","test",vec!["2 passed","1 failed"]),
            ("FAILED tests/test_x.py::test_adds - assert 1 == 2\n===== 1 failed, 2 passed in 0.12s =====","test",vec!["2 passed","1 failed"]),
            ("test result: FAILED. 1 passed; 1 failed; 0 ignored;","test",vec!["1 passed","1 failed"]),
            ("src/a.ts:3:7 - error TS2304: Cannot find name 'x'.","typecheck",vec!["1 error in 1 file"]),
            ("  27 passed (1.2m)","test",vec!["27 passed"]),
            (" 1 file changed, 1 insertion(+)","git",vec!["1 file","+1"]),
            ("added 12 packages, and audited 13 packages in 2s","install",vec!["added 12 packages"]),
            ("[1,2,3]","json",vec!["3 items"]),
        ];
        for (output, kind, expected) in cases {
            let fact = object(serde_json::json!({"output": output}));
            let fact = tool_facts(&fact);
            assert_eq!(fact.kind.as_deref(),Some(kind),"{output}");
            assert_eq!(fact.facts,expected,"{output}");
        }
        assert_eq!(tool_facts(&object(serde_json::json!({"output":"Tests  25 passed (25)","status":"running"}))),none());
        assert_eq!(tool_facts(&object(json!({"output":"the deploy passed 3 checks"}))),none());
    }
    #[test]
    fn pytest_counts_errors_and_skips_and_reads_go_tallies() {
        let fact = tool_facts(&object(json!({"output":"===== 3 errors, 1 skipped in 0.12s ====="})));
        assert_eq!(fact.facts, vec!["3 failed", "1 skipped"]);
        let packages = tool_facts(&object(json!({"output":"ok  \tex.com/a\t0.003s\nok  \tex.com/b\t(cached)"})));
        assert_eq!(packages.facts, vec!["2 packages ok"]);
        assert_eq!(packages.candidates.unwrap().first().unwrap().key, "runner");
    }

    #[test]
    fn reads_untracked_git_files_and_finds_status_after_one_git_flag() {
        let output = "On branch main\nChanges not staged for commit:\n  (use \"git add <file>...\" to update what will be committed)\n\tmodified:   src/a.ts\n\nUntracked files:\n  (use \"git add <file>...\" to include in what will be committed)\n\tnew.ts\n";
        let args = serde_json::to_string(&json!({"command":"git status"})).unwrap();
        let result = tool_facts(&object(json!({"args":args,"output":output})));
        assert_eq!(result.facts, vec!["1 changed", "1 new"]);
        assert_eq!(result.rows.unwrap().len(), 2);
        let args = serde_json::to_string(&json!({"command":"git --literal status"})).unwrap();
        let sparse = tool_facts(&object(json!({"args":args,"output":" M a\n?? b"})));
        assert_eq!(sparse.facts, vec!["1 changed", "1 new"]);
    }
}
