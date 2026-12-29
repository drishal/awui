//! A prompt's drawn shape (`src/web/draft-bus.ts` `quoteParts`/`asQuote` and
//! `src/web/components/LinkifiedText.tsx`): leading-`>` lines render as quote
//! blocks, raw http(s) links inside the rest render as links, and the text
//! itself never changes. Pure segmentation shared by every client.

use crate::link_text::linked_url;

/// One run of a prompt: a quoted passage (`>` lines) or plain text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromptPart {
    pub quote: bool,
    pub text: String,
}

/// A passage as a Markdown quote, one `"> "` per line (the web's `asQuote`).
pub fn as_quote(text: &str) -> String {
    text.trim()
        .split('\n')
        .map(|line| {
            if line.trim().is_empty() {
                ">".to_string()
            } else {
                format!("> {line}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// How much of a reply its Reply button quotes: enough to say which one is meant, as the agent already has the rest.
const REPLY_QUOTE: usize = 280;

/// The start of a reply as a quote, cut after a whole word, with the blank line the answer to it goes under
/// (`src/web/draft-bus.ts` `replyQuote`).
pub fn reply_quote(text: &str) -> String {
    let text = text.trim();
    let Some((end, _)) = text.char_indices().nth(REPLY_QUOTE) else { return format!("{}\n\n", as_quote(text)) };
    let cut = &text[..end];
    let cut = cut.rfind(char::is_whitespace).map_or(cut, |at| cut[..at].trim_end());
    format!("{}\n\n", as_quote(&format!("{cut}…")))
}

/// A prompt as the person wrote it (`src/shared/image-note.ts` `withoutImageNotes`):
/// the server's "[Image is saved as …]" lines out, since the image tiles show them.
pub fn without_image_notes(text: &str) -> String {
    if !text.contains("[Image is saved as ") {
        return text.to_string();
    }
    let note = |line: &str| line.starts_with("[Image is saved as ") && line.ends_with(" Read that file with your tools rather than asking me to resend it.]");
    text.split('\n').filter(|line| !note(line)).collect::<Vec<_>>().join("\n").trim().to_string()
}

/// A prompt's leading-`>` lines as quote blocks, the rest as plain text, in
/// order. Plain parts lose their surrounding blank lines; empty ones drop out.
pub fn quote_parts(text: &str) -> Vec<PromptPart> {
    let mut parts: Vec<PromptPart> = Vec::new();
    for line in text.split('\n') {
        let quote = line == ">" || line.starts_with("> ");
        let body = if quote {
            line.strip_prefix("> ").or_else(|| line.strip_prefix('>')).unwrap_or(line)
        } else {
            line
        };
        match parts.last_mut() {
            Some(last) if last.quote == quote => {
                last.text.push('\n');
                last.text.push_str(body);
            }
            _ => parts.push(PromptPart { quote, text: body.to_string() }),
        }
    }
    parts
        .into_iter()
        .map(|part| {
            if part.quote {
                part
            } else {
                PromptPart { quote: false, text: part.text.trim_matches('\n').to_string() }
            }
        })
        .filter(|part| part.quote || !part.text.is_empty())
        .collect()
}

/// One drawn segment of plain prompt text: words as they stand, or a valid
/// link with the text a reader sees and the destination it opens. Sentence
/// punctuation the web keeps outside the link arrives as its own text segment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PromptSegment {
    Text(String),
    Url { shown: String, href: String },
}

/// Split plain (non-quote) prompt text at its raw http(s) links, the web's
/// `LinkifiedText`: a token that is not a valid link stays as text.
pub fn linkified(text: &str) -> Vec<PromptSegment> {
    let mut out: Vec<PromptSegment> = Vec::new();
    let lower = text.to_ascii_lowercase();
    let mut at = 0usize;
    let mut scan = 0usize;
    while scan < lower.len() {
        let found = ["http://", "https://"].iter().filter_map(|scheme| lower[scan..].find(scheme).map(|i| scan + i)).min();
        let Some(start) = found else { break };
        let end = lower[start..].find(char::is_whitespace).map(|i| start + i).unwrap_or(lower.len());
        let raw = &text[start..end];
        match linked_url(raw) {
            Some(link) => {
                if start > at {
                    out.push(PromptSegment::Text(text[at..start].to_string()));
                }
                let shown = &raw[..raw.len() - link.tail.len()];
                out.push(PromptSegment::Url { shown: shown.to_string(), href: link.href.clone() });
                if !link.tail.is_empty() {
                    out.push(PromptSegment::Text(link.tail.clone()));
                }
                at = end;
            }
            None => {}
        }
        scan = end.max(start + 1);
    }
    if at < text.len() {
        out.push(PromptSegment::Text(text[at..].to_string()));
    }
    // Adjacent text (a link's tail and the words after it) draws as one run.
    let mut merged: Vec<PromptSegment> = Vec::with_capacity(out.len());
    for segment in out {
        match (merged.last_mut(), segment) {
            (Some(PromptSegment::Text(last)), PromptSegment::Text(text)) => last.push_str(&text),
            (_, segment) => merged.push(segment),
        }
    }
    out = merged;
    if out.is_empty() {
        out.push(PromptSegment::Text(text.to_string()));
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn image_notes_are_hidden_from_the_drawn_prompt() {
        let note = "[Image is saved as /tmp/awui-pastes/x/a.png. Read that file with your tools rather than asking me to resend it.]";
        assert_eq!(super::without_image_notes(&format!("describe it\n\n{note}")), "describe it");
        assert_eq!(super::without_image_notes(note), "");
        assert_eq!(super::without_image_notes("[Image is saved as] typed"), "[Image is saved as] typed");
    }

    use super::*;

    #[test]
    fn quote_parts_merge_runs_and_trim_plain_blanks() {
        let parts = quote_parts("\n> quoted one\n> quoted two\n\nplain words\n");
        assert_eq!(
            parts,
            vec![
                PromptPart { quote: true, text: "quoted one\nquoted two".into() },
                PromptPart { quote: false, text: "plain words".into() },
            ]
        );
        assert_eq!(quote_parts("just text"), vec![PromptPart { quote: false, text: "just text".into() }]);
        // The web's `/^>( |$)/`: `>` glued to a word is plain text, not a quote.
        assert_eq!(quote_parts(">only quote"), vec![PromptPart { quote: false, text: ">only quote".into() }]);
    }

    #[test]
    fn a_reply_quotes_its_start_up_to_a_whole_word() {
        assert_eq!(reply_quote(" short\nanswer "), "> short\n> answer\n\n");
        assert_eq!(reply_quote(&"word ".repeat(100)), format!("> {}…\n\n", ["word"; 56].join(" ")));
        assert_eq!(reply_quote(&"é".repeat(300)), format!("> {}…\n\n", "é".repeat(280)));
    }

    #[test]
    fn as_quote_prefixes_every_line() {
        assert_eq!(as_quote("one\n\ntwo\n"), "> one\n>\n> two");
        assert_eq!(as_quote("  \n"), ">");
    }

    #[test]
    fn linkified_splits_valid_links_and_keeps_the_tail_outside() {
        let segments = linkified("see https://example.com/a(b). then mail");
        assert_eq!(
            segments,
            vec![
                PromptSegment::Text("see ".into()),
                PromptSegment::Url { shown: "https://example.com/a(b)".into(), href: "https://example.com/a(b)".into() },
                PromptSegment::Text(". then mail".into()),
            ]
        );
        // An invalid destination stays whole text, exactly as the web draws it.
        assert_eq!(linkified("go http:// now"), vec![PromptSegment::Text("go http:// now".into())]);
        assert_eq!(linkified("no links"), vec![PromptSegment::Text("no links".into())]);
    }
}
