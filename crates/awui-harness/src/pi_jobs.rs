//! Pi-family extension messages that report a background task's outcome, normalized as
//! discrete reports rather than arbitrary notices attached to whatever call happens to be live.
use serde_json::{Value, json};

pub fn notify_reports(message: &Value) -> Vec<Value> {
    if message.get("customType").and_then(Value::as_str) != Some("subagent-notify") { return Vec::new() }
    let text = message.get("content").and_then(Value::as_str).unwrap_or("");
    let single = text.starts_with("Detached foreground task") || text.starts_with("Background task");
    if !single && !text.starts_with("Background tasks ") { return Vec::new() }
    let Some(at) = text.find("async directory: ") else { return Vec::new() };
    let directory = &text[at + "async directory: ".len()..];
    let id = directory.lines().next().unwrap_or("").trim_matches('/').rsplit('/').next().unwrap_or("");
    if id.is_empty() { return Vec::new() }
    vec![json!({"id":id,"status":if text.starts_with("Detached foreground") { "running" } else { "done" },"output":text.lines().skip(1).filter(|line| !line.is_empty()).collect::<Vec<_>>().join("\n").chars().take(12_000).collect::<String>()})]
}

pub fn task_reports(message: &Value) -> Vec<Value> {
    let mut out = Vec::new();
    let text = message.get("content").map(|content| {
        if let Some(text) = content.as_str() { text.to_string() }
        else { content.as_array().map(|blocks| blocks.iter().filter_map(|part| part.as_str()).collect::<Vec<_>>().join("\n")).unwrap_or_default() }
    }).unwrap_or_default();
    out.extend(message.get("details").and_then(|details| details.get("jobs")).and_then(Value::as_array).into_iter().flatten().filter_map(job_report));
    for part in text.split("<task-result ").skip(1) {
        let Some((attributes,body)) = part.split_once('>') else { continue };
        let Some(id) = attr(attributes,"id") else { continue };
        if !id.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte,b'_'|b'-'|b'.')) { continue }
        let status = attr(attributes,"status").unwrap_or("completed");
        let payload = body.split("</task-result>").next().unwrap_or(body);
        let output = payload.split_once("<output>").and_then(|(_,text)| text.split_once("</output>").map(|(text,_)| text)).or_else(|| {
            payload.split_once("<preview").and_then(|(_,tail)| tail.split_once('>').and_then(|(_,output)| output.split_once("</preview>").map(|(text,_)|text)))
        });
        out.push(json!({"id":id,"status":report_status(status),"output":output.map(str::trim).filter(|text| !text.is_empty()).map(|text| text.chars().take(12_000).collect::<String>())}));
    }
    out
}

fn attr<'a>(attributes: &'a str, name: &str) -> Option<&'a str> {
    let prefix = format!("{name}=\"");    let at = attributes.find(&prefix)? + prefix.len();
    let tail = &attributes[at..];
    Some(&tail[..tail.find('"')?])
}

fn report_status(raw: &str) -> &'static str {
    let status = raw.to_ascii_lowercase();
    if status.contains("fail") || status.contains("error") { "failed" }
    else if status.contains("stop") || status.contains("cancel") || status.contains("abort") { "stopped" }
    else if status.contains("run") || status.contains("active") || status.contains("start") { "running" }
    else { "done" }
}

fn job_report(row: &Value) -> Option<Value> {
    let id = row.get("id").or_else(|| row.get("jobId")).and_then(Value::as_str)?;
    if row.get("type").and_then(Value::as_str) != Some("task") { return None }
    let output = row.get("schema").and_then(|schema| schema.get("data")).map(|data| match data {
        Value::String(text) => text.chars().take(12_000).collect::<String>(),
        other => other.to_string().chars().take(12_000).collect(),
    }).unwrap_or_default();
    let mut out = json!({"id":id,"status":report_status(row.get("status").and_then(Value::as_str).unwrap_or("completed"))});
    if let Some(model) = row.get("resolvedModel") { out["model"] = model.clone(); }
    if !output.is_empty() { out["output"] = json!(output); }
    if let Some(duration) = row.get("durationMs").and_then(Value::as_i64) { out["durationMs"] = json!(duration); }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn async_results_report_status_and_the_owning_task() {
        let row = json!({"customType":"async-result","content":"<task-result id=\"bg-one\" status=\"completed\"><output>Task answered</output></task-result>"});
        let reports = task_reports(&row);
        assert_eq!(reports.len(),1);
        assert_eq!(reports[0]["id"],"bg-one");
        assert_eq!(reports[0]["status"],"done");
        assert_eq!(reports[0]["output"],"Task answered");
    }

    #[test]
    fn structured_job_reports_keep_their_model_and_not_the_html_mark() {
        let row = json!({"details":{"jobs":[{"id":"bg-2","type":"task","status":"failed","resolvedModel":"fake","schema":{"data":"failure"}}]}});
        let reports = task_reports(&row);
        assert_eq!(reports[0]["model"],"fake");
        assert_eq!(reports[0]["status"],"failed");
    }
}
