//! One session's hover-card preview, ported from `src/web/session-preview.ts`. Its one-line text
//! comes from the last answer, else the last prompt. A version key is `<session>@<updatedAt>` so
//! sidebar and dashboard share one read. Native callers supply results and cache maintenance; HTTP
//! and Promise rejection-to-null behavior are explicit inputs, never hidden in the pure formatter.

use serde::{Deserialize, Serialize};

/// How many versions a client remembers before the oldest is evicted.
pub const CACHE_LIMIT: usize = 200;

/// The bounded preview a server supplies for one session.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SessionPreview {
    pub prompt: Option<String>,
    pub answer: Option<String>,
    pub turns: f64,
    pub model: Option<String>,
    pub files: Vec<String>,
}

/// The last answer, else the last prompt, as plain words in one bounded line.
pub fn preview_line(preview: Option<&SessionPreview>) -> Option<String> {
    let text = preview?.answer.as_ref().or(preview?.prompt.as_ref())?;
    if text.is_empty() { return None; }
    // Each Markdown line is flattened independently before joining with a dot, as in the browser.
    let line = text.split('\n').map(|line| crate::plain_title::plain_title(line.trim()).split_whitespace().collect::<Vec<_>>().join(" ")).filter(|line| !line.is_empty()).collect::<Vec<_>>().join(" · ");
    if crate::strings::utf16_len(&line) <= 220 { Some(line) }
    else {
        let prefix = crate::strings::utf16_slice(&line, 0, 219);
        Some(format!("{}…", crate::strings::trim_js_end(&prefix)))
    }
}

/// A session's cache key; null or absent update times share the trailing empty version.
pub fn preview_key(session_id: &str, updated_at: Option<&str>) -> String { format!("{session_id}@{}", updated_at.unwrap_or_default()) }

/// A preview-fetch query in URLSearchParams order.
pub fn preview_query(harness_id: &str, workspace_id: &str, session_id: &str) -> String {
    format!("harnessId={}&workspaceId={}&sessionId={}", percent_encode(harness_id), percent_encode(workspace_id), percent_encode(session_id))
}

fn percent_encode(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') { out.push(byte as char); }
        else if byte == b' ' { out.push('+'); }
        else { out.push_str(&format!("%{byte:02X}")); }
    }
    out
}

/// One cached preview read, either found or replaced on its version conflict.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewFetch {
    pub key: String,
    pub value: Option<SessionPreview>,
    pub evict: Option<String>,
    pub cached: bool,
}

/// Answer a supplied version key from an insertion-ordered cache or replace its oldest version.
pub fn preview_fetch(cache: &mut Vec<(String, Option<SessionPreview>)>, key: &str, fetched: Option<SessionPreview>) -> PreviewFetch {
    if let Some((_, value)) = cache.iter().find(|(known, _)| known == key) {
        return PreviewFetch { key: key.into(), value: value.clone(), evict: None, cached: true };
    }
    cache.push((key.into(), fetched.clone()));
    let evict = if cache.len() > CACHE_LIMIT { cache.first().map(|(key, _)| key.clone()) } else { None };
    if evict.is_some() { cache.remove(0); }
    PreviewFetch { key: key.into(), value: fetched, evict, cached: false }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_the_answer_else_the_prompt_as_plain_words() {
        assert_eq!(preview_line(Some(&SessionPreview { prompt: Some("fix it".into()), answer: Some("Done.".into()), ..Default::default() })).as_deref(), Some("Done."));
        assert_eq!(preview_line(Some(&SessionPreview { prompt: Some("fix it".into()), ..Default::default() })).as_deref(), Some("fix it"));
        assert_eq!(preview_line(None), None);
        assert_eq!(preview_line(Some(&SessionPreview::default())), None);
        assert_eq!(preview_line(Some(&SessionPreview { answer: Some("## Result\n**Fixed** the `parser`\n- one\n- two".into()), ..Default::default() })).as_deref(), Some("Result · Fixed the parser · one · two"));
        assert_eq!(preview_line(Some(&SessionPreview { answer: Some(String::new()), ..Default::default() })), None);
    }

    #[test]
    fn cuts_a_long_line_to_220_utf16_units_with_an_ellipsis() {
        let long = preview_line(Some(&SessionPreview { answer: Some("word ".repeat(100)), ..Default::default() }.clone())).unwrap();
        assert!(crate::strings::utf16_len(&long) <= 220);
        assert!(long.ends_with('…'));
        assert_eq!(preview_line(Some(&SessionPreview { answer: Some("word".into()), ..Default::default() })).as_deref(), Some("word"));
    }

    #[test]
    fn keys_and_queries_keep_the_session_version() {
        assert_eq!(preview_key("s1", Some("2026-01-01T00:00:00Z")), "s1@2026-01-01T00:00:00Z");
        assert_eq!(preview_key("s1", None), "s1@");
        assert_eq!(preview_query("claude/code", "workspace 1", "a/b+c"), "harnessId=claude%2Fcode&workspaceId=workspace+1&sessionId=a%2Fb%2Bc");
    }

    #[test]
    fn cache_hits_one_version_and_evicts_the_oldest_after_200() {
        let mut cache = vec![];
        let preview = SessionPreview { answer: Some("Done".into()), ..Default::default() };
        assert!(preview_fetch(&mut cache, "s@1", Some(preview.clone())).value.is_some());
        assert_eq!(preview_fetch(&mut cache, "s@1", None).value, Some(preview.clone()));
        assert!(preview_fetch(&mut cache, "s@1", None).cached);
        for i in 1..201 { preview_fetch(&mut cache, &preview_key("s", Some(&i.to_string())), Some(preview.clone())); }
        let evicted = preview_fetch(&mut cache, "s@202", Some(preview));
        assert_eq!(evicted.evict, Some("s@1".into()));
        assert_eq!(cache.len(), 200);
    }
}
