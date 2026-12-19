//! The semantic-HTML form interaction from `src/shared/interaction-form.ts`: its opaque-origin document, bounded
//! submitted values, cancel and height messages. Pure; browser controls live in the embedded script. Navigation tags
//! are stripped verbatim with their tokenizer's quoted-attribute rule. No host DOM, storage, network or nonce API is read.

use crate::strings::utf16_slice;
use serde_json::{Map, Value};

pub const INTERACTION_FORM_SUBMIT: &str = "awui-interaction-form/submit";
pub const INTERACTION_FORM_CANCEL: &str = "awui-interaction-form/cancel";
pub const INTERACTION_FORM_HEIGHT: &str = "awui-interaction-form/height";
pub const INTERACTION_FORM_MIN_HEIGHT: f64 = 140.0;
pub const INTERACTION_FORM_MAX_HEIGHT: f64 = 560.0;

// ---------------------------------------------------------------- native forms
//
// A native client has no iframe: it draws the harness's semantic form itself. This is the one bounded
// reader the Rune card uses, against the same HTML `chat_form_document` frames (after the frame script's
// own Submit/Cancel row, which is not part of the payload). It is deliberately not an HTML parser: it
// reads only the controls the web form answers (checkbox/radio groups, text-like inputs, number inputs,
// selects), their labels and the nearest fieldset legend; anything else is dropped rather than guessed.

/// A value one control already carries: a ticked box, the text typed, the default a number starts from.
#[derive(Debug, Clone, PartialEq)]
pub enum FormValue {
    Text(String),
    Number(f64),
    /// A group's checked members, by their `value` attributes.
    Checked(Vec<String>),
}

/// The controls a native card draws, in source order.
#[derive(Debug, Clone, PartialEq)]
pub enum FormControl {
    /// One checkbox or radio group per `name`, in document order of their `<input>` tags.
    Group { legend: Option<String>, name: String, radio: bool, options: Vec<FormOption>, checked: Vec<String> },
    /// A single-line text-like input (`text`, `email`, `url`, `search`, `tel`) or a `type=number`.
    Field { label: String, name: String, number: bool, placeholder: String, value: String, min: Option<f64>, max: Option<f64> },
    /// A `<select>` with its options (one may be preselected); the answer is the chosen value.
    Select { label: String, name: String, options: Vec<String>, selected: String },
}

#[derive(Debug, Clone, PartialEq)]
pub struct FormOption {
    pub value: String,
    pub label: String,
    pub checked: bool,
}

/// The parsed form: its leading paragraphs (plain text), then its controls. Empty for a form with none.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NativeForm {
    /// Bounded plain-text lines before the first control (the question the form asks).
    pub intro: Vec<String>,
    pub controls: Vec<FormControl>,
}

#[derive(Clone, Default)]
struct Tag {
    name: String,
    attrs: std::collections::BTreeMap<String, String>,
}

impl Tag {
    fn attr(&self, key: &str) -> Option<&str> { self.attrs.get(key).map(String::as_str) }
    fn kind(&self) -> String { self.attr("type").unwrap_or("text").to_ascii_lowercase() }
}

/// Read a tag at `<` (bounded at the tag's end, honoring quoted attributes like the navigation stripper).
fn read_tag(html: &str, at: usize) -> Option<(Tag, usize)> {
    let bytes = html.as_bytes();
    let mut end = at + 1;
    let closing = bytes.get(end) == Some(&b'/');
    if closing { end += 1; }
    let name_start = end;
    while end < bytes.len() && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'-') { end += 1; }
    let name = html.get(name_start..end)?.to_ascii_lowercase();
    let mut attrs = std::collections::BTreeMap::new();
    let mut quote = None;
    let mut cur = String::new();
    let mut pieces: Vec<String> = Vec::new();
    while end < bytes.len() {
        let b = bytes[end];
        if quote.is_none() && (b == b'>') { break; }
        if quote.is_none() && b == b'/' && bytes.get(end + 1) == Some(&b'>') { end += 1; break; }
        if quote.is_none() && matches!(b, b'\'' | b'"') { quote = Some(b); cur.push(b as char); }
        else if quote == Some(b) { quote = None; cur.push(b as char); }
        else { cur.push(b as char); }
        if quote.is_none() && (b as char).is_whitespace() {
            if !cur.trim().is_empty() { pieces.push(cur.trim().to_string()); }
            cur.clear();
        }
        end += 1;
    }
    if end >= bytes.len() { return None; }
    if !cur.trim().is_empty() { pieces.push(cur.trim().to_string()); }
    // A closing tag (`</fieldset>`) still resets the block context, but carries no attributes and must not
    // parse as an open input; its name stays the element's so the caller can match on either.
    if closing { return Some((Tag { name: format!("/{name}"), attrs }, end + 1)); }
    for piece in pieces {
        // Remove the quotes around an attribute's value, so `name="t1"` and `name=t1` read alike.
        let Some((key, raw)) = piece.split_once('=') else { attrs.insert(piece, String::new()); continue };
        let mut value = raw.trim().to_string();
        if value.len() >= 2 && (value.starts_with('"') && value.ends_with('"') || value.starts_with('\'') && value.ends_with('\'')) {
            value = value[1..value.len() - 1].to_string();
        }
        attrs.insert(key.to_string(), unescape(&value));
    }
    Some((Tag { name, attrs }, end + 1))
}

/// The handful of entities a label carries; numeric references cover the rest of the common cases.
fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        let Some(end) = rest[at..].find(';').map(|e| at + e) else { out.push_str(&rest[at..]); return out };
        let entity = &rest[at + 1..end];
        let decoded = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some(' '),
            _ => entity.strip_prefix("#x").or_else(|| entity.strip_prefix("#X")).and_then(|hex| u32::from_str_radix(hex, 16).ok()).and_then(char::from_u32)
                .or_else(|| entity.strip_prefix('#').and_then(|dec| dec.parse::<u32>().ok()).and_then(char::from_u32)),
        };
        match decoded {
            Some(c) => out.push(c),
            None => out.push_str(&rest[at..=end]),
        }
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    out
}

/// Visible label text with the tags removed (a `<code>` span keeps its words), whitespace collapsed.
fn label_text(html: &str) -> String {
    let mut out = String::new();
    let mut rest = html;
    while let Some(at) = rest.find('<') {
        out.push_str(&rest[..at]);
        let Some(end) = rest[at..].find('>').map(|e| at + e) else { break };
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    unescape(out.split_whitespace().collect::<Vec<_>>().join(" ").trim())
}

/// Parse the HTML form the fake harness and omp's ask tool send into native controls.
/// Groups collapse by name (t1's three checkboxes are one answer), so the answer map's shape is
/// exactly the frame's `FormData`: a checked group's values, a text value, or a number.
pub fn parse_native_form(html: &str) -> NativeForm {
    let mut form = NativeForm::default();
    let mut at = 0usize;
    let mut legend: Option<String> = None;
    let mut order: Vec<String> = Vec::new();
    let mut groups: std::collections::BTreeMap<String, Vec<FormOption>> = std::collections::BTreeMap::new();
    let mut radios: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let mut controls: Vec<FormControl> = Vec::new();
    // The trailing paragraph between controls is not an intro: only lines before the first control count.
    let mut text_run = String::new();
    while at < html.len() {
        let Some(open) = html[at..].find('<').map(|i| at + i) else {
            if controls.is_empty() && groups.is_empty() { text_run.push_str(&html[at..]); }
            break;
        };
        if controls.is_empty() && groups.is_empty() { text_run.push_str(&html[at..open]); }
        let Some((tag, end)) = read_tag(html, open) else { break };
        at = end;
        match tag.name.as_str() {
            "fieldset" => { legend = None; }
            // A closing fieldset keeps the legend for the groups it enclosed: they are assembled at the end,
            // so the reset belongs to the next open tag only.
            "legend" => {
                if let Some(close) = html[at..].find("</legend>").map(|i| at + i) {
                    legend = Some(label_text(&html[at..close]));
                    at = close + "</legend>".len();
                }
            }
            "input" => {
                let Some(name) = tag.attr("name").map(str::to_string) else { continue };
                let kind = tag.kind();
                if matches!(kind.as_str(), "hidden") { continue; }
                // The label wraps its input (<label><input …> words</label>) or names it by `for`.
                let (label, next) = wrapping_label(html, end, &tag);
                at = next;
                match kind.as_str() {
                    "checkbox" | "radio" => {
                        let option = FormOption { value: tag.attr("value").unwrap_or("on").to_string(), label, checked: tag.attr("checked").is_some() };
                        groups.entry(name.clone()).or_default().push(option);
                        if kind == "radio" { radios.insert(name.clone()); }
                        if !order.contains(&name) { order.push(name); }
                    }
                    "number" | "text" | "email" | "url" | "search" | "tel" | "password" => {
                        controls.push(FormControl::Field {
                            label,
                            name,
                            number: kind == "number",
                            placeholder: tag.attr("placeholder").unwrap_or("").to_string(),
                            value: tag.attr("value").unwrap_or("").to_string(),
                            min: tag.attr("min").and_then(|v| v.parse().ok()),
                            max: tag.attr("max").and_then(|v| v.parse().ok()),
                        });
                    }
                    _ => {}
                }
            }
            "select" => {
                if let Some(close) = html[at..].find("</select>").map(|i| at + i) {
                    let body = &html[at..close];
                    let mut options = Vec::new();
                    let mut selected = None;
                    let mut scan = 0usize;
                    while let Some(o) = body[scan..].find("<option").map(|i| scan + i) {
                        let Some((tag, after)) = read_tag(body, o) else { break };
                        let end = body[after..].find("</option>").map(|i| after + i).unwrap_or(after);
                        let value = tag.attr("value").map(str::to_string).unwrap_or_else(|| label_text(&body[after..end]));
                        if tag.attr("selected").is_some() { selected = Some(value.clone()); }
                        options.push(value);
                        scan = end + "</option>".len().min(body.len().saturating_sub(end));
                        if scan >= body.len() { break; }
                    }
                    let picked = selected.or_else(|| options.first().cloned()).unwrap_or_default();
                    let name = tag.attr("name").unwrap_or("").to_string();
                    if !name.is_empty() && !options.is_empty() {
                        let (label, next) = wrapping_label(html, close + "</select>".len(), &tag);
                        controls.push(FormControl::Select { label, name, options, selected: picked });
                        at = next;
                    } else {
                        at = close + "</select>".len();
                    }
                }
            }
            "form" | "p" | "div" | "br" => {}
            _ => {}
        }
    }
    // A checked group is one control, in the place its first member appeared.
    for name in order {
        let Some(options) = groups.get(&name) else { continue };
        form.controls.push(FormControl::Group {
            legend: legend.clone(),
            name: name.clone(),
            radio: radios.contains(&name),
            checked: options.iter().filter(|o| o.checked).map(|o| o.value.clone()).collect(),
            options: options.clone(),
        });
    }
    form.controls.extend(controls);
    let intro = label_text(&text_run);
    // Keep the paragraphs rather than the markup: the card draws them as its own wrapped lines.
    form.intro = text_run.split("</p>").map(label_text).filter(|line| !line.is_empty()).take(4).collect();
    let _ = intro;
    form
}

/// The label's words around a control: `<label>Notes <input…></label>` wraps text *before* the input,
/// `<label><input…> words</label>` after it. A label referenced by `for`/`id` is found the same way.
fn wrapping_label(html: &str, after: usize, tag: &Tag) -> (String, usize) {
    if let Some(label) = tag.attr("aria-label") { return (label.to_string(), after); }
    // Open-label before this control: its opening tag and the input both lie inside the same `<label>`.
    let start = html[..after].rfind("<label");
    let close = html[after..].find("</label>").map(|i| after + i);
    if let (Some(start), Some(close)) = (start, close) {
        let after_open = html[start..].find('>').map(|i| start + i + 1).unwrap_or(start);
        let before = label_text(&html[after_open..after]);
        let trailer = label_text(&html[after..close]);
        // `<label>Notes <input type="text" name="notes" placeholder="Optional"></label>`: the words lead;
        // `<label><input> words</label>`: the words follow the control.
        if !before.is_empty() && trailer.is_empty() { return (before, close + "</label>".len()); }
        if !trailer.is_empty() {
            let both = if before.is_empty() { trailer } else { format!("{before} {trailer}") };
            return (both, close + "</label>".len());
        }
        if !before.is_empty() { return (before, after); }
    }
    if let Some(id) = tag.attr("id") {
        let needle = format!("for=\"{id}\"");
        if let Some(pos) = html.find(needle.as_str()).or_else(|| html.find(&format!("for='{id}'"))) {
            if let Some(end) = html[pos..].find("</label>").map(|i| pos + i) {
                let body = &html[pos..end];
                let text_start = body.find('>').map(|i| i + 1).unwrap_or(0);
                return (label_text(&body[text_start..]), after);
            }
        }
    }
    (tag.attr("placeholder").unwrap_or("").to_string(), after)
}

/// First answers as the form ships them (before the person edits): what a click on Submit sends now.
pub fn native_form_data(form: &NativeForm) -> Map<String, Value> {
    let mut data = Map::new();
    for control in &form.controls {
        match control {
            FormControl::Group { name, radio, options, .. } => {
                let mut checked = options.iter().filter(|o| o.checked).map(|o| Value::String(o.value.clone()));
                if *radio {
                    if let Some(value) = checked.next() { data.insert(name.clone(), value); }
                } else {
                    data.insert(name.clone(), Value::Array(checked.collect()));
                }
            }
            FormControl::Field { name, number, value, .. } => {
                data.insert(name.clone(), if *number { value.parse::<f64>().ok().and_then(serde_json::Number::from_f64).map(Value::Number).unwrap_or(Value::Null) } else { Value::String(value.clone()) });
            }
            FormControl::Select { name, selected, .. } => { data.insert(name.clone(), Value::String(selected.clone())); }
        }
    }
    data
}

/// A reported frame height clamped to the card's limits, with JavaScript rounding.
pub fn clamp_interaction_form_height(height: f64) -> f64 { INTERACTION_FORM_MAX_HEIGHT.min(INTERACTION_FORM_MIN_HEIGHT.max(crate::words::js_round(height))) }

fn form_value(value: &Value) -> Option<Value> {
    if let Some(text) = value.as_str() { return Some(Value::String(utf16_slice(text, 0, 100_000).into())); }
    if let Some(number) = value.as_f64().filter(|number| number.is_finite()) { return serde_json::Number::from_f64(number).map(Value::Number); }
    let values = value.as_array()?;
    if values.len() > 1000 || !values.iter().all(Value::is_string) { return None; }
    Some(Value::Array(values.iter().map(|entry| Value::String(utf16_slice(entry.as_str().unwrap_or_default(), 0, 10_000).into())).collect()))
}

/// The submitted data a frame posted, or `None` for any other message. Preserve object entry order.
pub fn read_interaction_form_submit(data: &Value) -> Option<Map<String, Value>> {
    if data.get("method") != Some(&Value::String(INTERACTION_FORM_SUBMIT.into())) { return None; }
    let values = data.get("data")?.as_object()?;
    let mut out = Map::new();
    for (name, raw) in values {
        if out.len() >= 500 { break; }
        if name.is_empty() || name.encode_utf16().count() > 200 { continue; }
        if let Some(value) = form_value(raw) { out.insert(name.clone(), value); }
    }
    Some(out)
}

/// Whether a frame posted a dismissal.
pub fn read_interaction_form_cancel(data: &Value) -> bool { data.as_object().is_some_and(|data| data.get("method") == Some(&Value::String(INTERACTION_FORM_CANCEL.into()))) }

/// The content height a frame reported, or `None` for another message or an invalid height.
pub fn read_interaction_form_height(data: &Value) -> Option<f64> {
    if data.get("method") != Some(&Value::String(INTERACTION_FORM_HEIGHT.into())) { return None; }
    data.get("height")?.as_f64().filter(|height| height.is_finite() && *height > 0.0)
}

fn has_http_equiv(tag: &str) -> bool {
    let lower = tag.to_ascii_lowercase();
    let mut quote = None;
    let mut previous = '\0';
    for (at, c) in lower.char_indices() {
        if let Some(delimiter) = quote {
            if c == delimiter { quote = None; }
        } else if matches!(c, '\'' | '"') { quote = Some(c); }
        else if lower[at..].starts_with("http-equiv") && matches!(previous, '\0' | ' ' | '\t' | '\n' | '\r' | '/' | '<') && lower[at + 10..].trim_start().starts_with('=') { return true; }
        previous = c;
    }
    false

}
/// Strip `<base>` and `<meta http-equiv=…>` tags. A `>` inside a quoted attribute does not end a tag.
pub fn strip_frame_navigation_tags(html: &str) -> String {
    let bytes = html.as_bytes();
    let mut out = String::new();
    let mut copied = 0;
    let mut at = 0;
    let lower = html.to_ascii_lowercase();
    while at < bytes.len() {
        if bytes[at] != b'<' { at += 1; continue; }
        let Some(kind) = ["meta", "base"].into_iter().find(|kind| lower[at..].starts_with(&format!("<{kind}")) && lower.as_bytes().get(at + kind.len() + 1).is_none_or(|byte| !byte.is_ascii_alphanumeric() && *byte != b'_')) else { at += 1; continue; };
        let mut end = at + 1;
        let mut quote = None;
        while end < bytes.len() {
            let byte = bytes[end];
            if quote.is_none() && matches!(byte, b'\'' | b'"') { quote = Some(byte); }
            else if quote == Some(byte) { quote = None; }
            else if quote.is_none() && byte == b'>' { break; }
            end += 1;
        }
        if end >= bytes.len() { break; }
        let tag = &html[at..=end];
        if kind == "base" || has_http_equiv(tag) {
            out.push_str(&html[copied..at]);
            copied = end + 1;
        }
        at = end + 1;
    }
    out.push_str(&html[copied..]);
    out
}

const FORM_CSS: &str = r#"
:root{color-scheme:dark;--bg:#15171c;--surface:#1d2027;--surface-2:#242832;--border:#343a46;--text:#e6e8ee;--text-2:#b5bac7;--muted:#858c9c;--accent:#5b8cff;--accent-fg:#fff;--font-sans:system-ui,-apple-system,"Segoe UI",sans-serif;--font-mono:ui-monospace,SFMono-Regular,Menlo,monospace}
html,body{margin:0;padding:0}
body{background:var(--bg);color:var(--text);font-family:var(--font-sans);font-size:14px;line-height:1.45;padding:10px 12px 12px}
form{display:flex;flex-direction:column;gap:8px}
p{margin:0 0 6px}
fieldset{margin:8px 0;padding:8px 10px;border:1px solid var(--border);border-radius:8px}
legend{padding:0 4px;color:var(--text-2);font-weight:600}
label{display:flex;align-items:flex-start;gap:7px;margin:3px 0;cursor:pointer}
label>input[type=radio],label>input[type=checkbox]{margin:3px 0 0;accent-color:var(--accent)}
input:not([type=radio]):not([type=checkbox]),select,textarea{background:var(--surface);color:var(--text);border:1px solid var(--border);border-radius:6px;padding:5px 8px;font:inherit;max-width:100%}
input:focus-visible,select:focus-visible,textarea:focus-visible{outline:2px solid var(--accent);outline-offset:1px}
textarea{min-height:64px;resize:vertical;width:100%}
pre{background:var(--surface-2);border:1px solid var(--border);border-radius:6px;padding:8px;overflow:auto}
code{font-family:var(--font-mono)}
table{border-collapse:collapse}
th,td{border:1px solid var(--border);padding:3px 6px;text-align:left}
img{max-width:100%;height:auto}
.awui-other{display:flex;align-items:center;gap:8px;margin:2px 0 6px 22px;color:var(--text-2)}
.awui-other input{flex:1}
.awui-actions{display:flex;align-items:center;justify-content:flex-end;gap:8px;margin-top:10px;padding-top:8px;border-top:1px solid var(--border)}
.awui-actions button{border:1px solid var(--border);border-radius:6px;padding:6px 14px;font:inherit;font-weight:600;cursor:pointer;background:var(--surface-2);color:var(--text)}
.awui-actions button[type=submit]{background:var(--accent);border-color:var(--accent);color:var(--accent-fg)}
.awui-actions button:disabled{opacity:.6;cursor:default}
"#;

const FORM_SCRIPT: &str = r#"(function(){
var FRAG="awui-theme";
var THEME="awui-html-render/theme";
var SUBMIT="awui-interaction-form/submit";
var CANCEL="awui-interaction-form/cancel";
var HEIGHT="awui-interaction-form/height";
var CHANNEL_KEY="awui-channel";var CHANNEL=(function(){try{var m=new RegExp("[#&]"+CHANNEL_KEY+"=([0-9a-f]{32})").exec(location.hash);return m?m[1]:"";}catch(e){return "";}})();
function post(message){try{message.channel=CHANNEL;parent.postMessage(message,"*");}catch(e){}}
function applyTheme(t){
  if(!t||typeof t!=="object"||!t.variables)return;
  var root=document.documentElement;
  if(t.appearance==="light"||t.appearance==="dark")root.style.colorScheme=t.appearance;
  for(var k in t.variables){if(/^--[a-z0-9-]+$/.test(k))root.style.setProperty(k,String(t.variables[k]).replace(/[;{}<>]/g,""));}
}
try{
  var m=new RegExp("[#&]"+FRAG+"=([^&]*)").exec(location.hash);
  if(m){applyTheme(JSON.parse(decodeURIComponent(m[1])));history.replaceState(history.state,"",location.pathname+location.search);}
}catch(e){}
window.addEventListener("message",function(e){
  var d=e.data;
  if(d&&typeof d==="object"&&d.method===THEME)applyTheme(d.theme);
});
function reportHeight(){
  var body=document.body,html=document.documentElement;
  var h=Math.ceil(Math.max(body?body.scrollHeight:0,html?html.scrollHeight:0));
  if(h>0)post({method:HEIGHT,height:h});
}
if(typeof ResizeObserver!=="undefined")new ResizeObserver(reportHeight).observe(document.documentElement);
window.addEventListener("load",reportHeight);reportHeight();

function start(){
var form=document.querySelector("form");
if(!form)return;
var controls=[],byName=new Map(),others=new Map();
function collect(){
  controls=[];byName=new Map();
  for(var i=0;i<form.elements.length;i++){
    var el=form.elements[i];
    if(!el.name||el.disabled)continue;
    var tag=el.tagName;
    if(tag!=="INPUT"&&tag!=="SELECT"&&tag!=="TEXTAREA")continue;
    if(tag==="INPUT"&&/^(button|submit|reset|image|file)$/i.test(el.type))continue;
    controls.push(el);
    var list=byName.get(el.name);
    if(!list){list=[];byName.set(el.name,list);}
    list.push(el);
  }
}
function labelText(el){
  var label=el.closest&&el.closest("label");
  var text=label?label.textContent:(el.getAttribute("aria-label")||"");
  return (text||"").replace(/\s+/g," ").trim();
}
// Radio and checkbox groups of two or more offer a free-text Other answer,
// unless one of their own options is labelled Other.
function addOthers(){
  byName.forEach(function(list,name){
    var first=list[0];
    if(first.tagName!=="INPUT")return;
    var choice=first.type==="radio"||first.type==="checkbox";
    if(!choice||list.length<2)return;
    if(list.some(function(el){return /^\s*other\b/i.test(labelText(el));}))return;
    var wrap=document.createElement("div");wrap.className="awui-other";
    var label=document.createElement("label");
    var input=document.createElement("input");
    input.type="text";input.placeholder="Other (type your own)";input.setAttribute("aria-label","Other answer for "+name);
    label.appendChild(document.createTextNode("Other"));label.appendChild(input);
    wrap.appendChild(label);
    var last=list[list.length-1];
    var anchor=last.closest&&last.closest("label")||last;
    (anchor.parentNode||form).insertBefore(wrap,anchor.nextSibling);
    others.set(name,input);
    // Typing an Other answer stands in for a radio group's choice, so the
    // browser's own required rule must not demand a radio as well; clearing it
    // restores the rule the form declared.
    list.forEach(function(el){if(el.required)el.setAttribute("data-required","1");});
    input.addEventListener("input",function(){
      var typed=input.value.trim()!=="";
      // Checkbox groups are validated as a group (see validGroups), never by
      // each box's own required flag.
      if(first.type!=="radio")return;
      list.forEach(function(el){el.required=typed?false:(el.getAttribute("data-required")==="1");});
    });
  });
  // A checkbox group's required rule is "at least one", not every checkbox.
  byName.forEach(function(list){
    if(list.length<2||list[0].type!=="checkbox")return;
    list.forEach(function(el){if(el.required){el.setAttribute("data-required","1");el.required=false;}});
    // A failed submit left "Select at least one" on the first box; picking any
    // box must clear it, or the browser blocks every later submit before this
    // page can hear it.
    list.forEach(function(el){el.addEventListener("change",function(){list.forEach(function(other){if("setCustomValidity" in other)other.setCustomValidity("");});});});
  });
}
function numeric(el){return el.tagName==="INPUT"&&(el.type==="number"||el.type==="range");}
function textValue(el){
  var text=el.value==null?"":String(el.value);
  if(numeric(el)&&text.trim()!==""){var n=Number(text);if(Number.isFinite(n))return n;}
  return text;
}
function buildData(){
  var data=Object.create(null);
  controls.forEach(function(el){if(el.type==="hidden")data[el.name]=el.value;});
  byName.forEach(function(list,name){
    var first=list[0];
    if(first.type==="hidden")return;
    if(first.tagName==="SELECT"){
      var selected=[];for(var i=0;i<first.selectedOptions.length;i++)selected.push(first.selectedOptions[i].value);
      data[name]=first.multiple&&first.options.length>1?selected:(selected.length?selected[0]:"");
      return;
    }
    if(first.tagName==="TEXTAREA"||(first.tagName==="INPUT"&&first.type!=="radio"&&first.type!=="checkbox")){
      data[name]=textValue(first);return;
    }
    var other=others.get(name);
    var typed=other?other.value.trim():"";
    if(first.type==="radio"){
      if(typed!==""){data[name]=typed;return;}
      var checked=list.find(function(el){return el.checked;});
      if(checked)data[name]=checked.value;
      return;
    }
    var values=list.filter(function(el){return el.checked;}).map(function(el){return el.value;});
    if(list.length>1){
      data[name]=typed!==""?values.concat(typed):values;
      return;
    }
    if(typed!==""){data[name]=typed;return;}
    if(values.length)data[name]=values[0];
  });
  return data;
}
function validGroups(){
  var ok=true;
  controls.forEach(function(el){if("setCustomValidity" in el)el.setCustomValidity("");});
  // omp treats a whitespace-only answer as empty; the browser's own required
  // rule does not, so a required text field says so before the data leaves.
  controls.forEach(function(el){
    if(el.type==="hidden"||el.type==="radio"||el.type==="checkbox"||el.tagName==="SELECT")return;
    if(el.required&&el.value.trim()===""){el.setCustomValidity("Required");ok=false;}
  });
  byName.forEach(function(list,name){
    if(list.length<2||list[0].type!=="checkbox")return;
    var required=list.some(function(el){return el.getAttribute("data-required")==="1";});
    var other=others.get(name);
    if(!required||list.some(function(el){return el.checked;})||(other&&other.value.trim()!==""))return;
    if("setCustomValidity" in list[0])list[0].setCustomValidity("Select at least one");
    ok=false;
  });
  return ok;
}
collect();
controls.forEach(function(el){
  if(el.tagName==="TEXTAREA"||(el.tagName==="INPUT"&&!/^(radio|checkbox|hidden|button|submit|reset|image|file)$/i.test(el.type)))el.addEventListener("input",function(){el.setCustomValidity("");});
});
addOthers();
var actions=document.createElement("div");actions.className="awui-actions";
var cancel=document.createElement("button");cancel.type="button";cancel.textContent="Cancel";
cancel.addEventListener("click",function(){post({method:CANCEL});});
var submit=document.createElement("button");submit.type="submit";submit.textContent="Submit";
actions.appendChild(cancel);actions.appendChild(submit);form.appendChild(actions);
form.addEventListener("submit",function(event){
  event.preventDefault();
  if(!validGroups()){form.reportValidity();return;}
  if(!form.checkValidity()){form.reportValidity();return;}
  post({method:SUBMIT,data:buildData()});
});
}
// The form's markup has to exist before controls are read or a button is added.
if(document.readyState==="loading")document.addEventListener("DOMContentLoaded",start);else start();
})();"#;

/// The document served for one form request. `nonce` permits only the host's own style and script.
pub fn interaction_form_document(html: &str, nonce: &str) -> String {
    format!("<!doctype html><html><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><style nonce=\"{nonce}\">{FORM_CSS}</style></head><body>{}<script nonce=\"{nonce}\">{FORM_SCRIPT}</script></body></html>", strip_frame_navigation_tags(html))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn carries_the_form_only_with_our_nonce_and_no_navigation_tags() {
        let document = interaction_form_document("<base href=\"https://evil.test/\"><meta http-equiv=\"refresh\" content=\"0;url=https://evil.test/\"><form><input name=\"q\"></form><script>alert(1)</script>", "abc123");
        assert!(document.contains("<form><input name=\"q\"></form>") && document.contains("<script>alert(1)</script>"));
        assert_eq!(document.matches("<script nonce=\"abc123\">").count(), 1);
        assert_eq!(document.matches("<style nonce=\"abc123\">").count(), 1);
        assert!(!document.contains("http-equiv") && !document.contains("<base"));
        assert!(document.contains("CHANNEL_KEY=\"awui-channel\"") && document.contains("message.channel=CHANNEL;parent.postMessage"));
    }

    #[test]
    fn strips_html_tags_using_quoted_attribute_tokenization() {
        assert_eq!(strip_frame_navigation_tags("<META content=\"a>b\" http-equiv=\"refresh\"><p>x</p>"), "<p>x</p>");
        assert_eq!(strip_frame_navigation_tags("<meta contents=\"http-equiv=refresh\"><form/>"), "<meta contents=\"http-equiv=refresh\"><form/>");
        assert_eq!(strip_frame_navigation_tags("<BASE x=\"\"><form/>"), "<form/>");
    }

    #[test]
    fn accepts_bounded_values_and_drops_other_entries() {
        let out = read_interaction_form_submit(&json!({"method":INTERACTION_FORM_SUBMIT,"data":{"t1":["a","b"],"notes":"keep","count":2,"bad":{"nested":true},"long":"x".repeat(100_001)}})).unwrap();
        assert_eq!(out["t1"], json!(["a","b"]));
        assert_eq!(out["long"].as_str().unwrap().len(), 100_000);
        assert!(read_interaction_form_submit(&json!({"method":"other","data":{}})).is_none());
        assert!(read_interaction_form_height(&json!({"method":INTERACTION_FORM_HEIGHT,"height":-1})).is_none());
        assert!(read_interaction_form_cancel(&json!({"method":INTERACTION_FORM_CANCEL})));
    }

    #[test]
    fn keeps_height_in_bounds_and_rounds_like_javascript() {
        assert_eq!(clamp_interaction_form_height(20.0), 140.0);
        assert_eq!(clamp_interaction_form_height(10_000.0), 560.0);
        assert_eq!(clamp_interaction_form_height(333.4), 333.0);
        assert_eq!(clamp_interaction_form_height(332.5), 333.0);
    }

    /// The fake harness's `formquestion` (`FAKE_FORM_HTML` in src/server/harness/fake.ts), verbatim:
    /// a checkbox group, a text field and a bounded number, so the native parser cannot drift from it.
    const FAKE_FORM_HTML: &str = r#"<form>
<p><b>Which models are safe to delete?</b> Ticked files are the evidence-backed tier.</p>
<fieldset>
<legend>Tier 1 — evidence says dead</legend>
<label><input type="checkbox" name="t1" value="mirai" checked> <code>qwen3.8-s/</code> 11.3 GiB</label>
<label><input type="checkbox" name="t1" value="lfm" checked> <code>LFM2.5-24B</code> 13.5 GiB</label>
<label><input type="checkbox" name="t1" value="bonsai"> <code>bonsai/</code> 39.0 GiB</label>
</fieldset>
<label>Notes <input type="text" name="notes" placeholder="Optional"></label>
<label>Count <input type="number" name="count" min="1" max="10" value="2"></label>
</form>"#;

    #[test]
    fn reads_the_fake_harness_form_as_native_controls() {
        let form = parse_native_form(FAKE_FORM_HTML);
        assert_eq!(form.controls.len(), 3, "{:?}", form.controls);
        let FormControl::Group { name, legend, options, checked, radio } = &form.controls[0] else { panic!("expected a group: {:?}", form.controls[0]) };
        assert_eq!(name, "t1");
        assert_eq!(legend.as_deref(), Some("Tier 1 — evidence says dead"));
        assert!(!radio);
        assert_eq!(options.iter().map(|o| o.value.as_str()).collect::<Vec<_>>(), ["mirai", "lfm", "bonsai"]);
        assert_eq!(checked, &["mirai".to_string(), "lfm".to_string()]);
        assert!(options[0].label.contains("qwen3.8-s/") && options[0].label.contains("11.3 GiB"), "{}", options[0].label);
        let FormControl::Field { name, number, placeholder, value, min, max, label, .. } = &form.controls[1] else { panic!("expected notes input") };
        assert_eq!((name.as_str(), number, placeholder.as_str(), value.as_str()), ("notes", &false, "Optional", ""));
        assert_eq!(label, "Notes");
        assert!(min.is_none() && max.is_none());
        let FormControl::Field { name, number, value, min, max, label, .. } = &form.controls[2] else { panic!("expected count input") };
        assert_eq!((name.as_str(), number, value.as_str()), ("count", &true, "2"));
        assert_eq!(label, "Count");
        assert_eq!((*min, *max), (Some(1.0), Some(10.0)));
        // The intro carries the question with the bold markers dropped and their words kept.
        assert_eq!(form.intro, vec!["Which models are safe to delete? Ticked files are the evidence-backed tier.".to_string()]);
    }

    #[test]
    fn submits_the_first_answers_exactly_as_the_frame_would() {
        let form = parse_native_form(FAKE_FORM_HTML);
        let data = native_form_data(&form);
        assert_eq!(data["t1"], json!(["mirai","lfm"]));
        assert_eq!(data["notes"], json!(""));
        assert_eq!(data["count"], json!(2.0));
    }

    #[test]
    fn radios_keep_one_choice_and_labels_through_for_attributes() {
        let form = parse_native_form("<form><fieldset><legend>Pick one</legend><input type=\"radio\" id=\"a\" name=\"mode\" value=\"fast\" checked><label for=\"a\">Fast &amp; loose</label><input type=\"radio\" id=\"b\" name=\"mode\" value=\"slow\"><label for=\"b\">Slow &lt;careful&gt;</label></fieldset><select name=\"lang\"><option value=\"ts\">TypeScript</option><option value=\"rust\" selected>Rust</option></select></form>");
        let FormControl::Group { name, radio, checked, options, .. } = &form.controls[0] else { panic!("expected one radio group") };
        assert!(radio);
        assert_eq!(name, "mode");
        assert_eq!(checked, &["fast".to_string()]);
        assert_eq!(options[0].label, "Fast & loose");
        assert!(options[1].label.contains("careful"));
        let FormControl::Select { name, selected, options, .. } = &form.controls[1] else { panic!("expected select") };
        assert_eq!((name.as_str(), selected.as_str()), ("lang", "rust"));
        assert_eq!(options.len(), 2);
        let data = native_form_data(&form);
        assert_eq!(data["mode"], json!("fast"));
        assert_eq!(data["lang"], json!("rust"));
    }

    #[test]
    fn a_label_before_the_input_names_the_field_not_its_placeholder() {
        let form = parse_native_form("<form><label>Notes <input type=\"text\" name=\"notes\" placeholder=\"Optional\"></label><label>Count <input type=\"number\" name=\"count\" min=\"1\" max=\"10\" value=\"2\"></label></form>");
        let FormControl::Field { label, .. } = &form.controls[0] else { panic!("text") };
        assert_eq!(label, "Notes");
        let FormControl::Field { label, .. } = &form.controls[1] else { panic!("number") };
        assert_eq!(label, "Count");
    }

    #[test]
    fn quoted_attributes_with_a_gt_sign_cannot_break_a_tag() {
        let form = parse_native_form("<form><input type=\"text\" name=\"note\" value=\"a>b\"><input type=\"checkbox\" name=\"c\" value=\"x\" checked></form>");
        assert_eq!(native_form_data(&form)["note"], json!("a>b"));
        assert_eq!(native_form_data(&form)["c"], json!(["x"]));
    }
}
