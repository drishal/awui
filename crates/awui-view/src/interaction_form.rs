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
}
