//! Rendered-page tool names and their spoofing boundary (`harness/render-token.ts`).
//! Only the actual render tool may carry a page reference: arbitrary command output that imitates
//! either the details shape or the MCP marker must never publish a card.
use serde_json::{Value, json};

pub const RENDER_TOOL: &str = "render_html";
pub const RENDER_MARKER: &str = "awui-html-render:";
pub const MCP_TOOL: &str = "mcp__awui__render_html";

/// The session entry awui's Pi extension writes when a script's inner call published a page. Pi keeps an inner
/// call's name and arguments but never its result, so this entry is the only record a reload can read.
pub const SCRIPT_PAGE_ENTRY: &str = "awui-render-page";

/// A script page entry's data -> the script's call id and its page.
pub fn script_page(data: &Value) -> Option<(String, Value)> {
    let (script, _) = data.get("toolCallId")?.as_str()?.split_once('/')?;
    Some((script.to_string(), html_render_ref(data)?))
}

/// The page one of a script's inner calls just published, from its own live result.
pub fn nested_page(details: &Value) -> Option<Value> {
    details.get("nestedCalls")?.get("calls")?.as_array()?.iter().rev().filter(|call| call["status"] == "done").find_map(|call| {
        html_render_from_details(call.get("name")?.as_str()?, call.get("arguments").unwrap_or(&Value::Null), call.get("details")?)
    })
}

pub fn is_html_render_call(name: &str, args: &Value) -> bool {
    crate::tool_kind::is_render_call(name, Some(args)) || matches!(name, MCP_TOOL | "awui.render_html")
        || crate::opencode_tools::tool_name(name,"render")==Some("render_html")
}

pub fn split_render_marker(output: &str) -> (String, Option<Value>) {
    let start = output.rfind(&format!("\n{RENDER_MARKER}")).map(|at| at + 1).or_else(|| output.starts_with(RENDER_MARKER).then_some(0));
    let Some(at) = start else { return (output.to_string(),None) };
    let tail = &output[at + RENDER_MARKER.len()..];
    let Some(line) = tail.lines().next() else { return (output.to_string(),None) };
    let Ok(value) = serde_json::from_str::<Value>(line) else { return (output.to_string(),None) };
    let Some(page) = html_render_ref(&json!({"htmlRender":value})) else { return (output.to_string(),None) };
    (if at == 0 { String::new() } else { output[..at.saturating_sub(1)].trim_end().to_string() },Some(page))
}

pub fn html_render_from_details(name: &str, args: &Value, details: &Value) -> Option<Value> {
    is_html_render_call(name,args).then(|| html_render_ref(details)).flatten()
}

pub fn html_render_ref(details: &Value) -> Option<Value> {
    let page = details.get("htmlRender")?;
    let id = page.get("id")?.as_str()?;
    if id.len() != 32 || !id.bytes().all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)) { return None }
    let height = page.get("height")?.as_f64()?;
    if !height.is_finite() { return None }
    let title = page.get("title").and_then(Value::as_str).unwrap_or("").trim().chars().take(200).collect::<String>();
    Some(json!({"id":id,"title":title,"height":height.round().clamp(80.0,2000.0) as i64}))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_the_render_tool_publishes_a_reference() {
        let page = json!({"htmlRender":{"id":"0123456789abcdef0123456789abcdef","title":"A chart","height":5000}});
        assert_eq!(html_render_from_details("render_html",&json!({}),&page).unwrap()["height"],2000);
        assert!(html_render_from_details("bash",&json!({"command":"echo htmlRender"}),&page).is_none());
        assert!(html_render_from_details("render_html",&json!({}),&json!({"htmlRender":{"id":"../bad","height":40}})).is_none());
    }

    #[test]
    fn opencode_accepts_only_its_own_bounded_render_family_name() {
        let details = json!({"htmlRender":{"id":"0123456789abcdef0123456789abcdef","title":"Page","height":90}});
        let name = format!("{}_render_html",crate::opencode_tools::server_name("render","1234abcd").unwrap());
        assert_eq!(html_render_from_details(&name,&json!({}),&details).unwrap()["title"],"Page");
        let foreign = name.replace("awui-r-","awui-o-");
        assert!(html_render_from_details(&foreign,&json!({}),&details).is_none());
        assert!(html_render_from_details("unrelated__render_html",&json!({}),&details).is_none());
    }

    #[test]
    fn an_mcp_marker_is_detached_from_its_output() {
        let (output,page) = split_render_marker("Published\nawui-html-render:{\"id\":\"0123456789abcdef0123456789abcdef\",\"height\":90}");
        assert_eq!(output,"Published");
        assert_eq!(page.unwrap()["height"],90);
        assert!(split_render_marker("awui-html-render:not-json").1.is_none());
    }
}
