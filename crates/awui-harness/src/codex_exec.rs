//! Codex's code-mode `exec` tool (`src/server/harness/codex-exec.ts`).
//!
//! Source is never evaluated. A nested row exists only for `tools.name(<literal arguments>)`
//! whose entire literal, closing parenthesis included, can be read. A dynamic call remains in
//! the source and has no invented row. Output command JSON is unwrapped for the existing script
//! card; report headers become walls times, not returned output.

use serde_json::{Map, Number, Value, json};
use crate::history::tool_summary;
use crate::chats::tool_paths;
use crate::tool_kind::tool_category;

#[derive(Debug)]
pub struct ExecShape {
    pub script: Value,
    pub output: String,
    pub truncated: bool,
    pub exit_code: Option<i64>,
    pub duration_ms: Option<i64>,
}

#[derive(Debug)]
struct Literal { value: Value, end: usize }
struct Parser<'a> { source: &'a [u8], at: usize }

impl<'a> Parser<'a> {
    fn skip(&mut self) { while self.source.get(self.at).is_some_and(u8::is_ascii_whitespace) { self.at += 1; } }
    fn literal(&mut self) -> Option<Literal> {
        self.skip();
        match self.source.get(self.at).copied()? {
            quote @ (b'"' | b'\'' | b'`') => self.quoted(quote),
            b'[' => self.array(),
            b'{' => self.object(),
            _ => self.scalar(),
        }
    }
    fn quoted(&mut self, quote: u8) -> Option<Literal> {
        let mut unescaped = String::new();
        let mut raw = String::new();
        let start = self.at;
        self.at += 1;
        while let Some(ch) = self.source.get(self.at).copied() {
            self.at += 1;
            if ch == b'$' && quote == b'`' && self.source.get(self.at) == Some(&b'{') { return None; }
            if ch == quote {
                let value = if quote == b'`' {
                    // The reference accepts only a template's simple escapes, never full JS evaluation.
                    unescaped
                } else {
                    if quote == b'\'' {
                        // A single-quoted literal has no JSON grammar of its own. Preserve its text and decode the escapes it shares.
                        let body = raw.replace("\\'", "'").replace("\\\"", "\"").replace('"', "\\\"");
                        serde_json::from_str(&format!("\"{body}\"")).ok()?
                    } else { serde_json::from_str(&format!("\"{raw}\"")).ok()? }
                };
                return Some(Literal { value: Value::String(value), end: self.at });
            }
            if ch == b'\\' {
                let next = self.source.get(self.at).copied()?;
                self.at += 1;
                if quote == b'`' {
                    if !matches!(next, b'`' | b'\\' | b'$') { return None; }
                    unescaped.push(next as char);
                    continue;
                }
                raw.push('\\');
                raw.push(next as char);
            } else {
                raw.push(ch as char);
                if quote == b'`' { unescaped.push(ch as char); }
            }
        }
        let _ = start;
        None
    }
    fn array(&mut self) -> Option<Literal> {
        self.at += 1;
        let mut values = Vec::new();
        loop {
            self.skip();
            if self.source.get(self.at) == Some(&b']') { return Some(Literal { value: Value::Array(values), end: self.at + 1 }); }
            let parsed = self.literal()?;
            values.push(parsed.value);
            self.at = parsed.end;
            self.skip();
            if self.source.get(self.at) == Some(&b']') { return Some(Literal { value: Value::Array(values), end: self.at + 1 }); }
            if self.source.get(self.at) != Some(&b',') { return None; }
            self.at += 1;
        }
    }
    fn object(&mut self) -> Option<Literal> {
        self.at += 1;
        let mut values = Map::new();
        loop {
            self.skip();
            if self.source.get(self.at) == Some(&b'}') { return Some(Literal { value: Value::Object(values), end: self.at + 1 }); }
            let key = if self.source.get(self.at).is_some_and(|c| c.is_ascii_alphabetic() || matches!(c, b'_' | b'$')) {
                let start = self.at;
                while self.source.get(self.at).is_some_and(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'$')) { self.at += 1; }
                let key = std::str::from_utf8(&self.source[start..self.at]).ok()?.to_string();
                self.skip();
                if self.source.get(self.at) != Some(&b':') { return None; }
                self.at += 1;
                key
            } else {
                let parsed = self.literal()?;
                let Value::String(key) = parsed.value else { return None };
                self.at = parsed.end;
                self.skip();
                if self.source.get(self.at) != Some(&b':') { return None; }
                self.at += 1;
                key
            };
            let value = self.literal()?;
            values.insert(key, value.value);
            self.at = value.end;
            self.skip();
            if self.source.get(self.at) == Some(&b'}') { return Some(Literal { value: Value::Object(values), end: self.at + 1 }); }
            if self.source.get(self.at) != Some(&b',') { return None; }
            self.at += 1;
        }
    }
    fn scalar(&mut self) -> Option<Literal> {
        let tail = std::str::from_utf8(&self.source[self.at..]).ok()?;
        for (text, value) in [("true", Value::Bool(true)), ("false", Value::Bool(false)), ("null", Value::Null)] {
            if tail.starts_with(text) { return Some(Literal { value, end: self.at + text.len() }); }
        }
        let end = tail.char_indices().take_while(|(_, c)| c.is_ascii_digit() || matches!(c, '-' | '+' | '.' | 'e' | 'E')).map(|(at, ch)| at + ch.len_utf8()).last().unwrap_or(0);
        if end == 0 { return None; }
        let number = tail[..end].parse::<f64>().ok()?;
        Some(Literal { value: Number::from_f64(number).map_or(Value::Null, Value::Number), end: self.at + end })
    }
}

pub fn calls(source: &str) -> Value {
    let mut rows = Vec::new();
    let bytes = source.as_bytes();
    let mut at = 0;
    while let Some(found) = source[at..].find("tools.") {
        let begin = at + found;
        at = begin + 6;
        let name_start = at;
        while bytes.get(at).is_some_and(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'$')) { at += 1; }
        let after_name = at;
        let name = &source[name_start..at];
        if name.is_empty() { continue; }
        while bytes.get(at).is_some_and(u8::is_ascii_whitespace) { at += 1; }
        if bytes.get(at) != Some(&b'(') { continue; }
        at += 1;
        let mut parser = Parser { source: bytes, at };
        let Some(parsed) = parser.literal() else {
            // An expression is not a literal call. Resume after its name, never at its first argument.
            at = parser.at.max(after_name);
            continue;
        };
        let mut end = parsed.end;
        while bytes.get(end).is_some_and(u8::is_ascii_whitespace) { end += 1; }
        if bytes.get(end) != Some(&b')') {
            at = after_name.max(end.saturating_sub(1));
            continue;
        }
        if ["text", "store", "load", "image", "audio", "generatedImage", "notify", "exit", "yield_control"].contains(&name) { continue; }
        let args = crate::history::js_numbers(&parsed.value).into_owned();
        let summary = tool_summary(&args, name);
        rows.push(json!({
            "id": format!("exec:{}", rows.len() + 1), "name": name,
            "args": args.to_string().chars().take(1000).collect::<String>(),
            "category": tool_category(name).as_str(), "summary": summary,
            "paths": tool_paths(&args), "status": "done",
        }));
        at = end + 1;
    }
    let dropped = rows.len().saturating_sub(64);
    let mut script = json!({"calls": rows.into_iter().skip(dropped).collect::<Vec<_>>()});
    if dropped > 0 { script["dropped"] = json!(dropped); }
    script
}

fn blocks(output: &Value) -> Vec<String> {
    match output {
        Value::String(text) => vec![text.clone()],
        Value::Array(parts) => parts.iter().filter_map(|part| part.get("text").and_then(Value::as_str).or_else(|| part.as_str())).filter(|text| !text.is_empty()).map(str::to_string).collect(),
        Value::Object(object) => object.get("text").and_then(Value::as_str).filter(|text| !text.is_empty()).map(|text| vec![text.to_string()]).unwrap_or_default(),
        _ => Vec::new(),
    }
}

pub fn output(output: &Value) -> ExecShape {
    let mut rendered = Vec::new();
    let mut duration_ms = None;
    let mut exit_code = None;
    for block in blocks(output) {
        if duration_ms.is_none() {
            let prefix = block.split_once("Wall time ").and_then(|(_, rest)| rest.split_once(" seconds"));
            if let Some((seconds, _)) = prefix.and_then(|(seconds, tail)| seconds.parse::<f64>().ok().map(|seconds| (seconds, tail))) {
                duration_ms = Some((seconds * 1000.0).round() as i64);
            }
        }
        let cleaned = crate::history::script_output(&block);
        if cleaned.is_empty() { continue; }
        let value = serde_json::from_str::<Value>(&cleaned);
        match value {
            Ok(Value::Object(object)) if object.get("output").is_some_and(Value::is_string) && (object.contains_key("exit_code") || object.contains_key("session_id") || object.contains_key("wall_time_seconds")) => {
                if let Some(text) = object.get("output").and_then(Value::as_str) { rendered.push(text.to_string()); }
                if let Some(code) = object.get("exit_code").and_then(Value::as_i64) { exit_code = Some(code); }
                if duration_ms.is_none() {
                    if let Some(seconds) = object.get("wall_time_seconds").and_then(Value::as_f64) { duration_ms = Some((seconds * 1000.0).round() as i64); }
                }
            }
            _ => rendered.push(cleaned),
        }
    }
    let script = json!({"calls": []});
    let raw = rendered.join("\n").trim_start_matches('\n').to_string();
    let truncated = raw.encode_utf16().count() > 16_000;
    let output = if !truncated { raw.clone() } else {
        let half = (16_000 - 40) / 2;
        let mut head = String::new();
        let mut used = 0;
        for ch in raw.chars() {
            if used + ch.len_utf16() > half { break; }
            used += ch.len_utf16();
            head.push(ch);
        }
        let mut tail = Vec::new();
        let mut used = 0;
        for ch in raw.chars().rev() {
            if used + ch.len_utf16() > half { break; }
            used += ch.len_utf16();
            tail.push(ch);
        }
        tail.reverse();
        let tail = tail.into_iter().collect::<String>();
        format!("{head}\n…[{} chars omitted]…\n{tail}", raw.encode_utf16().count() - head.encode_utf16().count() - tail.encode_utf16().count())
    };
    ExecShape { script, output, truncated, exit_code, duration_ms }
}

pub fn shape(source: &str, output: &Value) -> ExecShape {
    let mut parsed = self::output(output);
    parsed.script = calls(source);
    if parsed.exit_code.is_some_and(|code| code != 0) {
        for call in parsed.script["calls"].as_array_mut().into_iter().flatten().filter(|call| matches!(call["name"].as_str(), Some("exec_command" | "write_stdin"))) {
            call["status"] = json!("error");
        }
    }
    if parsed.script["calls"].as_array().is_some_and(|calls| calls.len() == 1) {
        if let Some(ms) = parsed.duration_ms { parsed.script["calls"][0]["durationMs"] = json!(ms); }
    }
    parsed
}

pub fn source(item: &Value) -> Option<String> {
    let name = item.get("tool").or_else(|| item.get("name")).and_then(Value::as_str)?;
    if name != "exec" { return None; }
    item.get("input").or_else(|| item.get("arguments")).and_then(|input| {
        input.as_str().map(str::to_string).or_else(|| input.get("code").or_else(|| input.get("input")).and_then(Value::as_str).map(str::to_string))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_static_inner_calls_are_listed() {
        let input = "const cmd = load(\"next\");\ntext(await tools.exec_command({cmd:\"git status\", tty: true}))\ntext(await tools.apply_patch(\"*** Begin Patch\\n*** End Patch\"))\ntext(await tools.exec_command({cmd:`git diff --${branch}`}))\ntext(await tools.exec_command({cmd}))\ntext(await tools.mcp__server__query({query:`awui`,options:{limit:3,tags:[\"code\",\"rust\"]}}))";
        let parsed = calls(input);
        let rows = parsed["calls"].as_array().unwrap();
        assert_eq!(rows.iter().map(|row| row["name"].as_str().unwrap()).collect::<Vec<_>>(), ["exec_command", "apply_patch", "mcp__server__query"]);
        assert_eq!(rows[0]["args"], json!({"cmd":"git status","tty":true}).to_string());
        assert_eq!(rows[1]["summary"], "*** Begin Patch *** End Patch");
    }

    #[test]
    fn literal_forms_cover_commands_and_nested_objects() {
        assert_eq!(calls("tools.exec_command({cmd:\"git status\"})")["calls"].as_array().map(Vec::len), Some(1));
        assert_eq!(calls("tools.exec_command({cmd:`git status`})")["calls"].as_array().map(Vec::len), Some(1));
        assert_eq!(calls("tools.mcp__server__query({query:`awui`,options:{limit:3}})")["calls"].as_array().map(Vec::len), Some(1));
        assert_eq!(calls("tools.exec_command({cmd:`git diff --${branch}`}) tools.exec_command({cmd:`git status`})")["calls"].as_array().map(Vec::len), Some(1));
    }

    #[test]
    fn output_removes_report_and_unwraps_command_json() {
        let shapes = shape("text(await tools.exec_command({cmd:`git status -sb`}))\n", &json!([
            {"type":"input_text","text":"Script completed\nWall time 5.7 seconds\nOutput:\n"},
            {"type":"input_text","text":"{\"chunk_id\":\"2cc5c6\",\"wall_time_seconds\":5.48,\"exit_code\":0,\"output\":\"* rust...origin/rust\\n\"}"},
        ]));
        assert_eq!(shapes.output, "* rust...origin/rust\n");
        assert_eq!(shapes.exit_code, Some(0));
        assert_eq!(shapes.duration_ms, Some(5700));
        assert_eq!(shapes.script["calls"][0]["summary"], "git status -sb");
        assert_eq!(shapes.script["calls"][0]["durationMs"], 5700);
    }

    #[test]
    fn an_oversized_result_keeps_its_truncation_marker() {
        let parsed = output(&json!([{"type":"input_text","text":json!({"exit_code":0,"output":"x".repeat(17_000)}).to_string()}]));
        assert!(parsed.truncated);
        assert!(parsed.output.contains("chars omitted"));
    }
}
