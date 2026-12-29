//! What a decision request may carry of a tool call, and what it must never carry.
//! `build_egress_state` is the only producer of the state a backend receives: the fold
//! already bounds output, so this clips to 4 KB (1 KB head, 3 KB tail), redacts remote
//! requests, then rewrites the workspace and home prefixes. A local backend gets the same
//! clip but no secret scrub, since nothing leaves the machine.
//! The ten secret rules are small ASCII scanners rather than a new regex dependency.

use serde::Serialize;
use serde_json::{Value, json};

pub const MAX_EGRESS_CHARS: usize = 4_096;
const HEAD_CHARS: usize = 1_024;
const MAX_STATE_CANDIDATES: usize = 24;

#[derive(Debug, Clone, PartialEq)]
pub struct EgressText {
    pub text: String,
    /// UTF-16 code units omitted by the clip, matching JavaScript's String.length accounting.
    pub omitted: usize,
}

/// JavaScript slices UTF-16 code units. A surrogate split at the exact boundary becomes
/// U+FFFD when JSON.stringify emits it, so use the same replacement in the request text.
pub(crate) fn utf16_prefix(text: &str, units: usize) -> String {
    String::from_utf16_lossy(&text.encode_utf16().take(units).collect::<Vec<_>>())
}

fn utf16_tail(text: &str, units: usize) -> String {
    let total = text.encode_utf16().count();
    String::from_utf16_lossy(&text.encode_utf16().skip(total.saturating_sub(units)).collect::<Vec<_>>())
}

/// Head and tail at MAX_EGRESS_CHARS, joined by the same omission marker the UI uses.
pub fn clip_for_send(output: &str) -> EgressText {
    let length = output.encode_utf16().count();
    if length <= MAX_EGRESS_CHARS {
        return EgressText { text: output.to_string(), omitted: 0 };
    }
    let head = utf16_prefix(output, HEAD_CHARS);
    let tail = utf16_tail(output, MAX_EGRESS_CHARS - HEAD_CHARS);
    let omitted = length - head.encode_utf16().count() - tail.encode_utf16().count();
    EgressText { text: format!("{head}…[{omitted} chars omitted]…{tail}"), omitted }
}

fn is_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

fn boundary(text: &str, at: usize) -> bool {
    at == text.len() || !is_word(text.as_bytes()[at])
}

/// One replacement range. A rule returns its exact end; the prefix used to identify it
/// is copied unchanged. Every index comes from ASCII match_indices or a known delimiter,
/// never from slicing up to an arbitrary byte that could fall inside a Unicode character.
struct Match {
    start: usize,
    end: usize,
    replacement: String,
}

fn replace_all<F>(text: &str, mut find: F) -> String
where
    F: FnMut(&str) -> Option<Match>,
{
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while let Some(found) = find(&text[at..]) {
        let start = at + found.start;
        let end = at + found.end;
        if start < at || end <= start || !text.is_char_boundary(start) || !text.is_char_boundary(end) {
            // A rule must not split a character. Stop rather than risk malformed or repeated output.
            break;
        }
        out.push_str(&text[at..start]);
        out.push_str(&found.replacement);
        at = end;
    }
    out.push_str(&text[at..]);
    out
}

fn replace_ascii_tokens(text: &str, prefix: &str, min_tail: usize, allowed: impl Fn(u8) -> bool, replacement: &str) -> String {
    replace_all(text, |tail| {
        for (start, _) in tail.match_indices(prefix) {
            let token_start = start + prefix.len();
            let mut end_at = token_start;
            while end_at < tail.len() && allowed(tail.as_bytes()[end_at]) {
                end_at += 1;
            }
            if (start == 0 || !is_word(tail.as_bytes()[start - 1])) && end_at - token_start >= min_tail && boundary(tail, end_at) {
                return Some(Match { start, end: end_at, replacement: replacement.to_string() });
            }
        }
        None
    })
}

fn redact_private_keys(text: &str) -> String {
    replace_all(text, |tail| {
        let mut from = 0;
        while let Some(found) = tail[from..].find("-----BEGIN ") {
            let start = from + found;
            let label = start + "-----BEGIN ".len();
            let Some(end_label) = tail[label..].find("PRIVATE KEY-----").map(|at| label + at) else { break };
            if tail[label..end_label].bytes().all(|byte| byte.is_ascii_uppercase() || byte == b' ') {
                let after = end_label + "PRIVATE KEY-----".len();
                if let Some(end) = tail[after..].find("-----END ").map(|at| after + at) {
                    let end_type = end + "-----END ".len();
                    if let Some(last) = tail[end_type..].find("PRIVATE KEY-----").map(|at| end_type + at) {
                        if tail[end_type..last].bytes().all(|byte| byte.is_ascii_uppercase() || byte == b' ') {
                            return Some(Match { start, end: last + "PRIVATE KEY-----".len(), replacement: "[redacted private key]".to_string() });
                        }
                    }
                }
            }
            from = label;
        }
        None
    })
}

fn redact_aws(text: &str) -> String {
    replace_all(text, |tail| {
        for (start, _) in tail.match_indices("AKIA") {
            let end = start + 20;
            if end <= tail.len()
                && tail[start + 4..end].bytes().all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit())
                && (start == 0 || !is_word(tail.as_bytes()[start - 1]))
                && boundary(tail, end)
            {
                return Some(Match { start, end, replacement: "[redacted aws key]".to_string() });
            }
        }
        None
    })
}

fn redact_authorization(text: &str) -> String {
    replace_all(text, |tail| {
        for (start, _) in tail.to_ascii_lowercase().match_indices("authorization:") {
            let mut at = start + "authorization:".len();
            while tail[at..].chars().next().is_some_and(char::is_whitespace) {
                at += tail[at..].chars().next().map(char::len_utf8).unwrap_or(1);
            }
            if !tail[at..].get(..6).is_some_and(|word| word.eq_ignore_ascii_case("bearer")) {
                continue;
            }
            at += 6;
            let before_space = at;
            while tail[at..].chars().next().is_some_and(char::is_whitespace) {
                at += tail[at..].chars().next().map(char::len_utf8).unwrap_or(1);
            }
            if at == before_space {
                continue;
            }
            let end = tail[at..].find(char::is_whitespace).map(|found| at + found).unwrap_or(tail.len());
            if end > at {
                return Some(Match { start: at, end, replacement: "[redacted]".to_string() });
            }
        }
        None
    })
}

fn redact_url_passwords(text: &str) -> String {
    replace_all(text, |tail| {
        for (start, _) in tail.match_indices("://") {
            let scheme = &tail[..start];
            let scheme_start = scheme.char_indices().rev().take_while(|(_, c)| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-')).map(|(at, _)| at).last().unwrap_or(scheme.len());
            if scheme_start == scheme.len() || !tail.as_bytes()[scheme_start].is_ascii_alphabetic() {
                continue;
            }
            let user_start = start + 3;
            let Some(colon) = tail[user_start..].find(':').map(|at| user_start + at) else { continue };
            if colon == user_start || tail[user_start..colon].contains(['/', '@']) || tail[user_start..colon].chars().any(char::is_whitespace) {
                continue;
            }
            let password = colon + 1;
            let Some(at) = tail[password..].find('@').map(|at| password + at) else { continue };
            if at == password || tail[password..at].contains('/') || tail[password..at].chars().any(char::is_whitespace) {
                continue;
            }
            return Some(Match { start: password, end: at, replacement: "[redacted]".to_string() });
        }
        None
    })
}

fn redact_named_secrets(text: &str) -> String {
    replace_all(text, |tail| {
        for start in tail.char_indices().filter(|(_, c)| c.is_ascii_alphabetic() || *c == '_').map(|(at, _)| at) {
            if start > 0 && is_word(tail.as_bytes()[start - 1]) {
                continue;
            }
            let end = tail[start..].find(|c: char| !is_word(c as u32 as u8) || !c.is_ascii()).map(|at| start + at).unwrap_or(tail.len());
            let name = &tail[start..end];
            if !["TOKEN", "KEY", "SECRET", "PASSWORD", "PASSWD"].iter().any(|part| name.to_ascii_uppercase().contains(part)) {
                continue;
            }
            let Some(equal) = tail[end..].chars().next().filter(|c| matches!(c, '=' | ':')) else { continue };
            let mut value = end + equal.len_utf8();
            while tail[value..].chars().next().is_some_and(char::is_whitespace) {
                value += tail[value..].chars().next().map(char::len_utf8).unwrap_or(1);
            }
            let value_end = tail[value..].find(char::is_whitespace).map(|at| value + at).unwrap_or(tail.len());
            if value_end > value {
                return Some(Match { start: value, end: value_end, replacement: "[redacted]".to_string() });
            }
        }
        None
    })
}

/// Replace every promised secret class with a short marker while preserving line structure.
pub fn redact_for_egress(text: &str) -> String {
    let mut text = redact_private_keys(text);
    for prefix in ["ghp_", "gho_", "ghu_", "ghs_"] {
        text = replace_ascii_tokens(&text, prefix, 20, |byte| byte.is_ascii_alphanumeric(), "[redacted github token]");
    }
    text = replace_ascii_tokens(&text, "github_pat_", 20, |byte| byte.is_ascii_alphanumeric() || byte == b'_', "[redacted github token]");
    text = replace_ascii_tokens(&text, "sk-", 20, |byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'), "[redacted api key]");
    text = redact_aws(&text);
    for letter in ['b', 'a', 'p', 'r', 's'] {
        let prefix = format!("xox{letter}-");
        text = replace_ascii_tokens(&text, &prefix, 10, |byte| byte.is_ascii_alphanumeric() || byte == b'-', "[redacted slack token]");
    }
    text = redact_authorization(&text);
    text = redact_url_passwords(&text);
    redact_named_secrets(&text)
}

/// Rewrite the project first: under home it is the longer of the two absolute prefixes.
pub fn relativize_for_egress(text: &str, home: &str, workspace: &str) -> String {
    let out = if workspace.len() > 1 { text.replace(workspace, ".") } else { text.to_string() };
    if home.len() > 1 { out.replace(home, "~") } else { out }
}

#[derive(Debug, Clone)]
pub struct EgressIdentity<'a> {
    pub harness: &'a str,
    pub workspace: &'a str,
    pub home: &'a str,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CandidatePair {
    pub key: String,
    pub value: Value,
}

/// Proposed values only: evidence and source stay out of the smaller state list.
pub fn candidate_pairs(item: &Value) -> Vec<CandidatePair> {
    item.get("candidates")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .take(MAX_STATE_CANDIDATES)
        .filter_map(|candidate| {
            let key = candidate.get("key").and_then(Value::as_str)?.to_string();
            let value = candidate.get("value").filter(|value| value.is_string() || value.is_number())?.clone();
            Some(CandidatePair { key, value })
        })
        .collect()
}

/// A call whose command and proposals are scrubbed too: a token can sit in the command line, and a proposal
/// is a line of the output.
pub fn scrubbed_item(item: &Value) -> Value {
    let mut item = item.clone();
    let clean = |value: &mut Value| if let Some(text) = value.as_str() { *value = Value::String(redact_for_egress(text)); };
    if let Some(summary) = item.get_mut("summary") { clean(summary); }
    for candidate in item.get_mut("candidates").and_then(Value::as_array_mut).into_iter().flatten() {
        for key in ["value", "evidence"] { if let Some(value) = candidate.get_mut(key) { clean(value); } }
    }
    item
}

/// The one egress state and the exact sent text whose fingerprint the cache uses.
/// The row's raw arguments, environment and sibling paths are not candidates for inclusion.
pub fn build_egress_state(item: &Value, identity: &EgressIdentity<'_>, remote: bool) -> (Value, String) {
    let scrubbed_item = remote.then(|| scrubbed_item(item));
    let item = scrubbed_item.as_ref().unwrap_or(item);
    let clipped = clip_for_send(item.get("output").and_then(Value::as_str).unwrap_or(""));
    let scrubbed = if remote { redact_for_egress(&clipped.text) } else { clipped.text };
    let sent = relativize_for_egress(&scrubbed, identity.home, identity.workspace);
    let truncated = item.get("truncated").and_then(Value::as_bool).unwrap_or(false) || clipped.omitted > 0;
    let state = json!({
        "harness": identity.harness,
        "tool": item.get("name").and_then(Value::as_str).unwrap_or(""),
        "command": relativize_for_egress(item.get("summary").and_then(Value::as_str).unwrap_or(""), identity.home, identity.workspace),
        "ended": item.get("status").and_then(Value::as_str).unwrap_or(""),
        "truncated": truncated,
        "output": sent,
        "sniffer_candidates": candidate_pairs(item),
    });
    (state, sent)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: &str = "/home/dev";
    const WORKSPACE: &str = "/home/dev/proj";
    const GITHUB_PROBE: &str = "ghp_abcdefghijklmnopqrstuvwxyz0123456789";
    const OPENAI_PROBE: &str = "sk-abcdefghijklmnopqrstuvwxyz0123456789ABCD";
    const PEM_PROBE: &str = "b3BlbnNzaC1rZXktdjEAAAAABG5vbmUAAAAEbm9uZQAAAAAAAAABAAAAMwAAAAtz";

    fn identity() -> EgressIdentity<'static> {
        EgressIdentity { harness: "claude", workspace: WORKSPACE, home: HOME }
    }

    fn item(output: &str) -> Value {
        json!({
            "kind":"tool", "id":"t:1", "name":"Bash", "args":"", "status":"error", "output":output,
            "truncated":false, "category":"command", "toolKind":"command", "summary":format!("npx playwright test {WORKSPACE}/e2e/checkout.spec.ts"), "paths":[]
        })
    }

    #[test]
    fn short_output_is_whole_and_long_output_keeps_one_kb_head_and_three_kb_tail() {
        assert_eq!(clip_for_send("two lines\n"), EgressText { text: "two lines\n".to_string(), omitted: 0 });
        let head = format!("HEAD-LINE-ONE\n{}", "a".repeat(2_000));
        let middle = "m".repeat(14_000);
        let tail = "Test Files  1 failed (1)\n      Tests  2 failed (2)\n";
        let clipped = clip_for_send(&(head + &middle + tail));
        assert!(clipped.omitted > 0);
        assert!(clipped.text.len() <= MAX_EGRESS_CHARS + 64);
        assert!(clipped.text.starts_with("HEAD-LINE-ONE"));
        assert!(clipped.text.ends_with(tail));
        assert!(clipped.text.find("chars omitted").unwrap() <= 1_100);
        assert!(clipped.text.len() - clipped.text.find("chars omitted").unwrap() > 3_000);
    }

    #[test]
    fn clip_counts_utf16_units_and_replaces_a_boundary_surrogate() {
        let long = "a".repeat(HEAD_CHARS - 1) + "😀" + &"z".repeat(MAX_EGRESS_CHARS);
        let clipped = clip_for_send(&long);
        assert!(clipped.text.starts_with(&format!("{}�…[", "a".repeat(HEAD_CHARS - 1))));
        assert_eq!(clipped.omitted, long.encode_utf16().count() - MAX_EGRESS_CHARS);
    }

    #[test]
    fn strips_every_secret_class_and_keeps_report_lines() {
        let poisoned = [
            "-----BEGIN RSA PRIVATE KEY-----",
            "MIIEowIBAAKCAQEAy7Vb",
            "-----END RSA PRIVATE KEY-----",
            &format!("token: {GITHUB_PROBE}"),
            "pat github_pat_11ABCDEFG0123456789_abcdefghijklmnop",
            "Authorization: Bearer abcdef0123456789",
            &format!("OPENAI_API_KEY={OPENAI_PROBE}"),
            "aws AKIAIOSFODNN7EXAMPLE",
            "slack xoxb-123456789012-abcdefghijkl",
            "DATABASE_URL=postgres://awui:hunter2@db.internal:5432/awui",
            "GIT_SSH_KEY: /home/dev/.ssh/id_ed25519",
        ]
        .join("\n");
        let clean = redact_for_egress(&poisoned);
        for probe in ["MIIEowIBAAKCAQEAy7Vb", "ghp_abcdefghij", "github_pat_11ABCDEFG", "Bearer abcdef0123456789", "sk-abcdefghijkl", "AKIAIOSFODNN7EXAMPLE", "xoxb-123456789012", "hunter2"] {
            assert!(!clean.contains(probe), "secret survived: {probe}");
        }
        assert!(clean.contains("OPENAI_API_KEY="));
        assert!(clean.contains("postgres://awui:[redacted]@"));
        assert!(clean.contains("[redacted private key]"));
        for line in ["token: ", "pat ", "OPENAI_API_KEY=", "aws ", "slack ", "DATABASE_URL="] {
            assert!(clean.contains(line));
        }
        assert_eq!(clean.lines().filter(|line| !line.trim().is_empty()).count(), 9);
        assert_eq!(relativize_for_egress("see /home/dev/proj/src/a.ts and /home/dev/notes.md", HOME, WORKSPACE), "see ./src/a.ts and ~/notes.md");
    }

    #[test]
    fn state_is_bounded_to_the_allowed_fields_and_candidates() {
        let mut call = item("Running 2 tests using 1 worker");
        call["candidates"] = json!([
            {"key":"runner","value":"playwright","source":"sniffer","evidence":"Running 2 tests"},
            {"key":"failing_test","value":"checkout › pays with a card","source":"sniffer"}
        ]);
        let (state, sent) = build_egress_state(&call, &identity(), true);
        assert_eq!(state, json!({
            "harness":"claude", "tool":"Bash", "command":"npx playwright test ./e2e/checkout.spec.ts", "ended":"error",
            "truncated":false, "output":"Running 2 tests using 1 worker",
            "sniffer_candidates":[{"key":"runner","value":"playwright"},{"key":"failing_test","value":"checkout › pays with a card"}]
        }));
        assert_eq!(sent, "Running 2 tests using 1 worker");
        let (clipped, _) = build_egress_state(&item(&"x".repeat(20_000)), &identity(), true);
        assert_eq!(clipped["truncated"], true);
        assert!(clipped["output"].as_str().unwrap().len() < 5_000);
    }

    #[test]
    fn state_never_carries_raw_arguments_environment_or_a_sibling_path() {
        let mut call = item("Running 1 test using 1 worker");
        call["args"] = json!(format!("{{\"command\":\"npx playwright test\",\"env\":{{\"GITHUB_TOKEN\":\"{GITHUB_PROBE}\"}},\"cwd\":\"/home/dev/elsewhere\"}}"));
        let (state, _) = build_egress_state(&call, &identity(), true);
        let wire = json!({"model":"typesafe/jev-1.14.0","state":state}).to_string();
        assert!(!wire.contains("GITHUB_TOKEN"));
        assert!(!wire.contains("/home/dev"));
    }

    #[test]
    fn remote_is_scrubbed_local_is_not_and_both_are_clipped() {
        let poisoned = item(&format!("Authorization: Bearer {GITHUB_PROBE}\n2 failed"));
        let (remote, _) = build_egress_state(&poisoned, &identity(), true);
        let (local, sent) = build_egress_state(&poisoned, &identity(), false);
        assert!(!remote["output"].as_str().unwrap().contains(GITHUB_PROBE));
        assert!(local["output"].as_str().unwrap().contains(GITHUB_PROBE));
        assert_eq!(sent, local["output"]);
    }

    #[test]
    fn a_real_poisoned_fixture_carries_no_probe_secret() {
        let output = format!("Running 9 tests using 2 workers\n  1) [chromium] › e2e/deploy.spec.ts:11:3 › deploy › reaches the staging host\n     Error: connect ECONNREFUSED 10.0.0.4:443\nAuthorization: Bearer {GITHUB_PROBE}\nDATABASE_URL=postgres://awui:hunter2@db.internal:5432/awui\nOPENAI_API_KEY={OPENAI_PROBE}\n-----BEGIN OPENSSH PRIVATE KEY-----\n{PEM_PROBE}\n-----END OPENSSH PRIVATE KEY-----\n");
        let (state, _) = build_egress_state(&item(&output), &identity(), true);
        let wire = json!({"model":"typesafe/jev-1.14.0","state":state}).to_string();
        for probe in [GITHUB_PROBE, OPENAI_PROBE, PEM_PROBE, "hunter2"] {
            assert!(!wire.contains(probe));
        }
    }

    #[test]
    fn candidate_count_is_bounded() {
        let candidates: Vec<Value> = (0..30).map(|n| json!({"key":"failed","value":n,"source":"sniffer"})).collect();
        let call = json!({"candidates":candidates});
        assert_eq!(candidate_pairs(&call).len(), MAX_STATE_CANDIDATES);
    }
}
