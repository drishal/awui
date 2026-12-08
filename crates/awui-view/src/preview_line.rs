//! The one line a session's card shows of its preview, so the web's cards and atui's board word it alike.
//! It uses the shared plain-title Markdown stripping, then joins non-empty lines with a dot and bounds the result.

use crate::plain_title::plain_title;
use serde::{Deserialize, Serialize};

/// What a history picker or hover card shows of a session.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SessionPreview {
    pub prompt: Option<String>,
    pub answer: Option<String>,
    pub turns: f64,
    pub model: Option<String>,
    pub files: Vec<String>,
}

/// The last answer, else the last prompt, collapsed into one plain line. Null when neither carries text.
pub fn preview_line(preview: Option<&SessionPreview>) -> Option<String> {
    let text = preview?.answer.as_deref().or(preview?.prompt.as_deref())?;
    if text.is_empty() { return None; }
    let lines = text.split('\n').filter_map(|line| {
        let plain = plain_title(crate::strings::trim_js(line));
        let plain = crate::session_groups::flatten_whitespace(&plain);
        let plain = crate::strings::trim_js(&plain);
        (!plain.is_empty()).then(|| plain.to_string())
    }).collect::<Vec<_>>();
    let line = lines.join(" · ");
    // Take 219 units first, then trim: the web's cut+trim can leave a shorter preview.
    Some(if crate::strings::utf16_len(&line) > 220 { format!("{}…", crate::strings::trim_js_end(&crate::strings::utf16_slice(&line, 0, 219))) } else { line })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn preview(prompt: Option<&str>, answer: Option<&str>) -> SessionPreview { SessionPreview { prompt: prompt.map(Into::into), answer: answer.map(Into::into), turns: 1.0, model: None, files: Vec::new() } }

    #[test]
    fn takes_answer_else_prompt_and_null_for_no_text() {
        assert_eq!(preview_line(Some(&preview(Some("fix it"), Some("Done.")))).as_deref(), Some("Done."));
        assert_eq!(preview_line(Some(&preview(Some("fix it"), None))).as_deref(), Some("fix it"));
        assert_eq!(preview_line(Some(&preview(None, None))), None);
        assert_eq!(preview_line(None), None);
    }

    #[test]
    fn strips_markers_line_by_line_and_joins_with_a_dot() {
        assert_eq!(preview_line(Some(&preview(None, Some("## Result\n**Fixed** the `parser`\n- one\n- two")))).as_deref(), Some("Result · Fixed the parser · one · two"));
    }

    #[test]
    fn cuts_a_long_line_and_then_trims() {
        let line = preview_line(Some(&preview(None, Some(&"word ".repeat(100))))).unwrap();
        assert!(crate::strings::utf16_len(&line) <= 220);
        assert!(line.ends_with('…'));
    }
}
