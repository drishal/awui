//! An omp eval cell's output in the pieces its card draws (`src/shared/eval-output.ts`): text as it came, a value the
//! cell showed as JSON, `commit`'s file listing, `commit.show()`'s hunks as a diff, and a failure's traceback after
//! what was printed before it. A line that does not fit one of omp's shapes exactly is left as text, never guessed at.

use crate::strings::trim_js;
use crate::unified_diff::{DiffKind, DiffLine};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Whether a listed file goes into the commit: all of its change, part of it, or none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Selected { All, Some, None }

/// One file of a `commit` listing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvalFile {
    pub path: String,
    pub added: usize,
    pub removed: usize,
    pub selected: Selected,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum EvalPiece {
    Text { text: String },
    /// A value it showed, as JSON.
    Json { json: String },
    Files { files: Vec<EvalFile> },
    /// One file's change; `note` says so when less than all of it is selected.
    Diff {
        path: String,
        added: usize,
        removed: usize,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        note: Option<String>,
        lines: Vec<DiffLine>,
    },
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EvalOutput {
    pub printed: Vec<EvalPiece>,
    /// What it failed with, apart from what it printed first.
    pub error: Option<String>,
}

/// Digits at the start of `text`, and what follows them.
fn digits(text: &str) -> Option<(u64, &str)> {
    let end = text.bytes().take_while(u8::is_ascii_digit).count();
    if end == 0 { return None; }
    Some((text[..end].parse().ok()?, &text[end..]))
}

/// `+12 −3`, `+12` or `−3` at the start of `text`, and what follows it.
fn counts(text: &str) -> Option<(usize, usize, &str)> {
    if let Some(rest) = text.strip_prefix('−') {
        let (removed, rest) = digits(rest)?;
        return Some((0, removed as usize, rest));
    }
    let (added, rest) = digits(text.strip_prefix('+')?)?;
    match rest.strip_prefix(" −").and_then(digits) {
        Some((removed, rest)) => Some((added as usize, removed as usize, rest)),
        None => Some((added as usize, 0, rest)),
    }
}

/// What follows a file's counts, without omp's punctuation: `  [Main]` is "Main".
fn row_note(rest: &str) -> Option<String> {
    let (said, owner) = match rest.strip_suffix(']').and_then(|body| body.rfind('[').map(|at| (&body[..at], &body[at + 1..]))) {
        Some((said, owner)) if !owner.is_empty() && !owner.contains(']') => (said, owner),
        _ => (rest, ""),
    };
    let said = trim_js(said.trim_start_matches(|c: char| c == ';' || c.is_whitespace()));
    let parts: Vec<&str> = [said, owner].into_iter().filter(|part| !part.is_empty()).collect();
    (!parts.is_empty()).then(|| parts.join(" · "))
}

/// `  ✓ src/app.ts  +3 −1  [Main]`: the path ends at the first double space a count follows.
fn file_row(line: &str) -> Option<EvalFile> {
    let rest = line.strip_prefix("  ")?;
    let mark = rest.chars().next()?;
    let selected = match mark { '✓' => Selected::All, '◐' => Selected::Some, '·' => Selected::None, _ => return None };
    let rest = rest[mark.len_utf8()..].strip_prefix(' ')?;
    let first = rest.chars().next()?.len_utf8();
    for (at, _) in rest.match_indices("  ").chain(rest.match_indices("   ").map(|(at, gap)| (at + 1, gap))).filter(|(at, _)| *at >= first) {
        let Some((added, removed, tail)) = counts(&rest[at + 2..]) else { continue };
        if !tail.is_empty() && !tail.starts_with([' ', ';']) { continue; }
        return Some(EvalFile { path: rest[..at].into(), added, removed, selected, note: row_note(tail) });
    }
    None
}

/// `src/app.ts  +3 −1 of +3 −1 selected`: the path, the part in the commit in omp's words, and the whole change.
fn diff_head(line: &str) -> Option<(&str, &str, &str)> {
    if line.starts_with(char::is_whitespace) { return None; }
    let body = line.strip_suffix(" selected")?;
    let gap = body.find("  ").filter(|at| *at > 0)?;
    let of = body.rfind("of ")?;
    if of < gap + 2 { return None; }
    let whole = &body[of + 3..];
    counts(whole).filter(|(_, _, rest)| rest.is_empty())?;
    Some((&body[..gap], trim_js(&body[gap + 2..of]), whole))
}

/// `@@ -38,0 +39,1 @@  hunk 1`: the old and the new side's first line.
fn hunk(line: &str) -> Option<(u64, u64)> {
    let (old, rest) = digits(line.strip_prefix("@@ -")?)?;
    let (_, rest) = digits(rest.strip_prefix(',')?)?;
    let (new, rest) = digits(rest.strip_prefix(" +")?)?;
    let (_, rest) = digits(rest.strip_prefix(',')?)?;
    let (_, rest) = digits(rest.strip_prefix(" @@  hunk ")?)?;
    rest.is_empty().then_some((old, new))
}

/// `  1a ✓ Main` as the words that head its lines. The id is what `take` and `drop` are given; one in the commit needs no more said.
fn unit(line: &str) -> Option<String> {
    let rest = line.strip_prefix("  ")?;
    let (_, tail) = digits(rest)?;
    let tail = tail.trim_start_matches(|c: char| c.is_ascii_lowercase());
    let id = &rest[..rest.len() - tail.len()];
    let tail = tail.strip_prefix(' ')?;
    let mark = tail.chars().next()?;
    let state = match mark { '✓' => "", '?' => " · needs review", '·' => " · left out", _ => return None };
    let owner = tail[mark.len_utf8()..].strip_prefix(' ').filter(|owner| !owner.is_empty())?;
    Some(format!("{id} · {owner}{state}"))
}

/// A file's hunks from the top of `lines`, and how many lines they took; none when what is there is not one.
fn read_diff(lines: &[&str]) -> Option<(Vec<DiffLine>, usize)> {
    hunk(lines.first()?)?;
    let mut out = Vec::new();
    let (mut old_no, mut new_no, mut in_unit, mut taken) = (0, 0, false, 0);
    for line in lines {
        if let Some((old, new)) = hunk(line) {
            (old_no, new_no, in_unit) = (old, new, false);
        } else if let Some(words) = unit(line) {
            out.push(DiffLine::new(DiffKind::Hunk, words));
            in_unit = true;
        } else if let Some(text) = line.strip_prefix("    +").filter(|_| in_unit) {
            out.push(DiffLine { line: Some(new_no), ..DiffLine::new(DiffKind::Add, text) });
            new_no += 1;
        } else if let Some(text) = line.strip_prefix("    -").filter(|_| in_unit) {
            out.push(DiffLine { line: Some(old_no), ..DiffLine::new(DiffKind::Del, text) });
            old_no += 1;
        } else {
            break;
        }
        taken += 1;
    }
    out.iter().any(|line| line.kind != DiffKind::Hunk).then_some((out, taken))
}

/// Printed text with every `commit` listing and diff in it told apart from the words around them.
fn read_printed(text: &str, out: &mut Vec<EvalPiece>) {
    let lines: Vec<&str> = text.split('\n').collect();
    let mut plain: Vec<&str> = Vec::new();
    let flush = |plain: &mut Vec<&str>, out: &mut Vec<EvalPiece>| {
        let words = plain.join("\n");
        let words = words.trim_matches('\n');
        if !trim_js(words).is_empty() { out.push(EvalPiece::Text { text: words.into() }); }
        plain.clear();
    };
    let mut i = 0;
    while i < lines.len() {
        if let Some((path, chosen, whole)) = diff_head(lines[i]) && let Some((diff, taken)) = read_diff(&lines[i + 1..]) {
            flush(&mut plain, out);
            let (added, removed, _) = counts(whole).unwrap_or_default();
            let note = (chosen != whole).then(|| format!("{} selected", if chosen.is_empty() { "none" } else { chosen }));
            out.push(EvalPiece::Diff { path: path.into(), added, removed, note, lines: diff });
            i += 1 + taken;
            continue;
        }
        let files: Vec<EvalFile> = lines[i..].iter().map_while(|line| file_row(line)).collect();
        if !files.is_empty() {
            flush(&mut plain, out);
            i += files.len();
            out.push(EvalPiece::Files { files });
            continue;
        }
        plain.push(lines[i]);
        i += 1;
    }
    flush(&mut plain, out);
}

/// Whether a line opens a failure: Python's traceback, or an error named at the start of the line (`TypeError: …`).
fn opens_error(line: &str) -> bool {
    if line.starts_with("Traceback (most recent call last):") { return true; }
    let name = line.split(':').next().unwrap_or("");
    name.bytes().all(|byte| byte.is_ascii_alphabetic() || byte == b'_' || byte == b'.') && ["Error", "Exception", "Interrupt"].iter().any(|end| name.ends_with(end))
}

/// omp's last line on a failed cell, which the row's own mark already says.
fn without_exit_note(text: &str) -> &str {
    let body = text.trim_end();
    let bare = body.trim_end_matches(|c: char| c.is_ascii_digit());
    if bare.len() == body.len() { return text; }
    bare.strip_suffix("Command exited with code ").filter(|before| before.ends_with('\n')).map_or(text, |before| before.trim_end_matches('\n'))
}

/// `output` in the pieces to draw, in order. `views` are the values the cell showed (`{ text, json }`); `failed` is the
/// call's own status.
pub fn eval_output(output: &str, views: &[Value], failed: bool) -> EvalOutput {
    let mut printed = output;
    let mut error = None;
    if failed {
        let said = without_exit_note(output);
        // A failure worded some other way (a timeout) has no line to split at: all of it is the error.
        let mut at = 0;
        let mut found = 0;
        for line in said.split_inclusive('\n') {
            if opens_error(line.strip_suffix('\n').unwrap_or(line)) { found = at; break; }
            at += line.len();
        }
        let words = said[found..].trim_matches('\n');
        error = (!words.is_empty()).then(|| words.to_string());
        printed = said[..found].strip_suffix('\n').unwrap_or(&said[..found]);
    }
    let mut pieces = Vec::new();
    for view in views {
        let (Some(text), Some(json)) = (view.get("text").and_then(Value::as_str), view.get("json").and_then(Value::as_str)) else { continue };
        // The output is bounded, so a value from its cut middle is simply not found, and nothing stands in for it.
        let Some(at) = printed.find(text) else { continue };
        read_printed(&printed[..at], &mut pieces);
        pieces.push(EvalPiece::Json { json: json.into() });
        printed = &printed[at + text.len()..];
    }
    read_printed(printed, &mut pieces);
    EvalOutput { printed: pieces, error }
}
