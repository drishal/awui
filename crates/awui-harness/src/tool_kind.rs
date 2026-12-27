// What a tool call is: its category, and the row family a client draws it as.
//
// The reference decides this once on the server so no client re-derives it from a
// name (`src/server/harness/agent-events.ts` and `src/shared/tool-row.ts`). The
// rules are a chain of name tests, in a fixed order: an earlier rule wins, and the
// order is the behaviour — `todo_write` is not a write, and `write_stdin` is a
// command. Porting them as one ordered chain keeps that, where a lookup table would
// silently change which rule answers.
//
// Matching is hand-written rather than regex: the crate takes no regex dependency,
// and each test below is the one pattern it replaces.

/// The eight families a call can be counted under.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolCategory {
    Read,
    Edit,
    Write,
    Command,
    Search,
    Web,
    Agent,
    Other,
}

impl ToolCategory {
    pub fn as_str(self) -> &'static str {
        match self {
            ToolCategory::Read => "read",
            ToolCategory::Edit => "edit",
            ToolCategory::Write => "write",
            ToolCategory::Command => "command",
            ToolCategory::Search => "search",
            ToolCategory::Web => "web",
            ToolCategory::Agent => "agent",
            ToolCategory::Other => "other",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "read" => ToolCategory::Read,
            "edit" => ToolCategory::Edit,
            "write" => ToolCategory::Write,
            "command" => ToolCategory::Command,
            "search" => ToolCategory::Search,
            "web" => ToolCategory::Web,
            "agent" => ToolCategory::Agent,
            "other" => ToolCategory::Other,
            _ => return None,
        })
    }
}

/// The orchestration tools awui's own MCP server registers, as a call may name them.
const ORCHESTRATION_TOOLS: [&str; 7] = [
    "delegate_task",
    "task_status",
    "task_cancel",
    "thread_send",
    "thread_read",
    "thread_wait",
    "list_profiles",
];

/// The MCP server the same tools reach Claude Code, Codex, and DSH through.
const ORCH_MCP_PREFIX: &str = "mcp__awui-orchestrate__";
/// OpenCode registers awui's servers per chat: `awui-r-<id>_<tool>`, `awui-o-<id>_<tool>`.
const AWUI_MCP_SERVER_PREFIX: &str = "awui-";

fn is_agent_tool(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    matches!(
        n.as_str(),
        "task" | "subagent" | "agent" | "delegate" | "delegate_task" | "spawn_agent" | "spawn_agents" | "spawn_subagent"
    )
}

/// A rule's `(^|_)word($|_)`: the word must stand alone, so `todo_write` is not a
/// write and `rewrite` is not a write either.
fn has_word(n: &str, words: &[&str]) -> bool {
    n.split(|c: char| !c.is_ascii_alphanumeric())
        .any(|part| words.contains(&part))
}

/// awui's own per-chat OpenCode server's tool, as `awui-<letter>-<id>_<tool>`.
fn awui_opencode_tool<'a>(name: &'a str, letter: char) -> Option<&'a str> {
    let prefix = format!("{AWUI_MCP_SERVER_PREFIX}{letter}-");
    let rest = name.strip_prefix(&prefix)?;
    let at = rest.find('_')?;
    let id = &rest[..at];
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit()) {
        return None;
    }
    let tool = &rest[at + 1..];
    if tool.is_empty() { None } else { Some(tool) }
}

pub fn awui_opencode_family(name: &str) -> Option<&'static str> {
    if awui_opencode_tool(name, 'r').is_some() {
        return Some("render");
    }
    if awui_opencode_tool(name, 'o').is_some() {
        return Some("orchestrate");
    }
    None
}

/// The orchestration tool a call names, plain or through either MCP spelling.
fn orchestration_tool(name: &str) -> Option<&str> {
    let bare = match name.strip_prefix(ORCH_MCP_PREFIX) {
        Some(rest) => rest,
        None => awui_opencode_tool(name, 'o').unwrap_or(name),
    };
    ORCHESTRATION_TOOLS.contains(&bare).then_some(bare)
}

/// The MCP server whose tool a name is: `mcp__<server>__<tool>`, or awui's own
/// per-chat servers on OpenCode.
pub fn mcp_server_of(name: &str) -> Option<String> {
    if let Some(rest) = name.strip_prefix("mcp__")
        && let Some(at) = rest.find("__")
    {
        return Some(rest[..at].to_string());
    }
    awui_opencode_family(name).map(|_| "awui".to_string())
}

/// A call's category from its name alone, in the reference's order.
pub fn tool_category(name: &str) -> ToolCategory {
    let n = name.to_ascii_lowercase();
    // A todo list is no file: todo_write is not a write.
    if n.contains("todo") {
        return ToolCategory::Other;
    }
    // Codex's stdin writer is a shell call, not a file write.
    if n == "write_stdin" {
        return ToolCategory::Command;
    }
    if is_agent_tool(name) {
        return ToolCategory::Agent;
    }
    if n.contains("web") || n.contains("fetch") || n.contains("browse") || n.contains("url") || n.contains("http") {
        return ToolCategory::Web;
    }
    // Claude Code spells a notebook's verb inside one word.
    if n.starts_with("notebook_edit") || n.starts_with("notebookedit") {
        return ToolCategory::Edit;
    }
    if n.starts_with("notebook_read") || n.starts_with("notebookread") {
        return ToolCategory::Read;
    }
    if has_word(
        &n,
        &[
            "edit",
            "ast_edit",
            "apply_patch",
            "patch",
            "diff",
            "multi_edit",
            "str_replace",
            "replace",
            "delete",
            "move",
            "rename",
        ],
    ) {
        return ToolCategory::Edit;
    }
    if n == "skill" || n == "load_skill" {
        return ToolCategory::Read;
    }
    if n == "insert" {
        return ToolCategory::Edit;
    }
    if has_word(&n, &["write", "create", "new_file", "save"]) {
        return ToolCategory::Write;
    }
    if n.contains("grep")
        || n.contains("glob")
        || n.contains("find")
        || n.contains("search")
        || n.contains("list")
        || n.contains("lsp")
        || has_word(&n, &["ls"])
    {
        return ToolCategory::Search;
    }
    if has_word(&n, &["read", "view", "cat", "open"]) {
        return ToolCategory::Read;
    }
    if n.contains("bash")
        || n.contains("shell")
        || n.contains("exec")
        || n.contains("run")
        || n.contains("eval")
        || n.contains("terminal")
        || n.contains("pwsh")
        || n.contains("command")
        || n.contains("python")
        || n.contains("ssh")
    {
        return ToolCategory::Command;
    }
    ToolCategory::Other
}

/// A call's category: what the adapter said the call is, when it said a plain
/// category, else what its name says. A family kind (a plan, a test run, an MCP
/// server) says nothing about the category, so the name still answers.
pub fn category_of(kind: Option<&str>, name: &str) -> ToolCategory {
    kind.and_then(ToolCategory::parse).unwrap_or_else(|| tool_category(name))
}

/// A plan handed over for review, and the harnesses that write their list through a tool.
pub fn is_plan_call(name: &str, has_plan: bool) -> bool {
    if has_plan {
        return true;
    }
    let n = name.to_ascii_lowercase();
    n.contains("todo")
        || n.contains("exitplanmode")
        || n.contains("plan_mode")
        || has_word(&n, &["plan"])
}

/// Tool names that hand over a plan for review; their `plan` argument is Markdown.
const PLAN_TOOLS: [&str; 3] = ["exitplanmode", "exit_plan_mode", "plan_mode_complete"];
/// A plan is bounded by itself, apart from the arguments' own cut.
pub const MAX_PLAN_CHARS: usize = 32_000;

fn bounded_plan(plan: &str) -> Option<String> {
    let text = plan.trim();
    if text.is_empty() {
        return None;
    }
    // Counted in UTF-16 units, as the reference's string length is.
    if text.encode_utf16().count() > MAX_PLAN_CHARS {
        let mut units = 0;
        let mut cut = text.len();
        for (at, ch) in text.char_indices() {
            units += ch.len_utf16();
            if units > MAX_PLAN_CHARS {
                cut = at;
                break;
            }
        }
        return Some(format!("{}\n\n…", &text[..cut]));
    }
    Some(text.to_string())
}

/// The plan a call proposes, or `None` when it is not a plan call: the plan arrives as the
/// call's own `plan` argument, apart from the arguments' 4 KB cut.
pub fn plan_from_args(name: &str, args: Option<&serde_json::Value>) -> Option<String> {
    if !PLAN_TOOLS.contains(&name.to_ascii_lowercase().as_str()) {
        return None;
    }
    bounded_plan(args?.get("plan")?.as_str()?)
}

/// The plan a call's result hands over, when the harness sends the plan as its own item
/// rather than as an argument (Codex's `plan` entry): `details.plan`.
pub fn plan_from_details(details: Option<&serde_json::Value>) -> Option<String> {
    let details = details?;
    if !details.is_object() {
        return None;
    }
    bounded_plan(details.get("plan")?.as_str()?)
}

/// A background job's surface, read from the name and the raw arguments.
pub fn job_surface_of(name: &str, args: Option<&serde_json::Value>) -> Option<&'static str> {
    let n = name.to_ascii_lowercase();
    match n.as_str() {
        "wait" | "await" => return Some("wait"),
        "job" | "jobs" | "bg_status" => return Some("list"),
        "bg_task" => {
            let status = args
                .and_then(|args| args.get("action"))
                .and_then(|action| action.as_str())
                == Some("status");
            return Some(if status { "list" } else { "start" });
        }
        _ => {}
    }
    if name == "Bash" && args.and_then(|args| args.get("run_in_background")).and_then(|v| v.as_bool()) == Some(true) {
        return Some("background");
    }
    if name == "TaskStop" {
        return Some("stop");
    }
    None
}

/// Whether a call publishes a page: the render tool under any of its names, or a
/// write to the tool device.
pub fn is_render_call(name: &str, args: Option<&serde_json::Value>) -> bool {
    if name == "render_html" || name == "render-html" || name == "html_render" {
        return true;
    }
    if awui_opencode_tool(name, 'r') == Some("render_html") {
        return true;
    }
    // A write to a tool device (`write xd://render_html`) publishes a page too.
    let target = args
        .and_then(|args| args.get("path").or_else(|| args.get("file_path")))
        .and_then(|path| path.as_str())
        .unwrap_or("");
    target.starts_with("xd://") && target.contains("render")
}

/// The row family a tool item is drawn as (`toolKindOf`): its category, or the
/// family that fits it better. `item` is the tool item being settled; `parsed_kind`
/// is what the call's own output said it was, when the output facts have been read.
pub fn tool_kind_of(item: &serde_json::Value, parsed_kind: Option<&str>) -> String {
    let name = item.get("name").and_then(|v| v.as_str()).unwrap_or("");
    let args = item.get("args").and_then(|v| v.as_str()).map(|text| {
        serde_json::from_str::<serde_json::Value>(text).unwrap_or(serde_json::Value::Null)
    });
    let category = item
        .get("category")
        .and_then(|v| v.as_str())
        .map(|text| ToolCategory::parse(text).unwrap_or(ToolCategory::Other))
        .unwrap_or_else(|| tool_category(name));

    // A delegation through awui's own surface stays an agent call.
    if orchestration_tool(name).is_some() {
        return "agent".to_string();
    }
    if let Some(server) = mcp_server_of(name) {
        return format!("mcp:{server}");
    }
    // omp's eval spawns agents from inside code, so the result's own shape says it.
    if item.get("subagents").is_some_and(|v| !v.is_null()) {
        return "agent".to_string();
    }
    if item.get("htmlRender").is_some_and(|v| !v.is_null()) || is_render_call(name, args.as_ref()) {
        return "render".to_string();
    }
    if item.get("script").is_some_and(|v| !v.is_null()) {
        return "script".to_string();
    }
    let has_plan = item.get("plan").is_some_and(|v| !v.is_null());
    if is_plan_call(name, has_plan) {
        return if name.to_ascii_lowercase().contains("todo") {
            "todo".to_string()
        } else {
            "plan".to_string()
        };
    }
    if (name == "ask" || name == "clarify") && category == ToolCategory::Other {
        return "ask".to_string();
    }
    if name == "working_directory" && category == ToolCategory::Other {
        return "cwd".to_string();
    }
    let has_jobs = item
        .get("jobs")
        .and_then(|v| v.as_array())
        .is_some_and(|jobs| !jobs.is_empty());
    if category != ToolCategory::Command
        && (has_jobs || job_surface_of(name, args.as_ref()).is_some())
    {
        return "job".to_string();
    }
    // A command whose output is a runner's summary is a test run, and says so only
    // when it settled.
    if category == ToolCategory::Command && parsed_kind == Some("test") {
        return "test".to_string();
    }
    category.as_str().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn item(name: &str, category: &str) -> serde_json::Value {
        json!({ "kind": "tool", "name": name, "category": category, "args": "{}" })
    }

    #[test]
    fn a_category_comes_from_the_name_in_the_references_order() {
        // The two rules that must answer before "write" and "command".
        assert_eq!(tool_category("todo_write"), ToolCategory::Other);
        // PowerShell 7 names itself without the word "shell" (DeepSeek Harness on Windows calls its tool this).
        assert_eq!(tool_category("pwsh"), ToolCategory::Command);
        assert_eq!(tool_category("write_stdin"), ToolCategory::Command);
        assert_eq!(tool_category("Task"), ToolCategory::Agent);
        assert_eq!(tool_category("webfetch"), ToolCategory::Web);
        assert_eq!(tool_category("NotebookEdit"), ToolCategory::Edit);
        assert_eq!(tool_category("apply_patch"), ToolCategory::Edit);
        assert_eq!(tool_category("write_file"), ToolCategory::Write);
        assert_eq!(tool_category("grep"), ToolCategory::Search);
        assert_eq!(tool_category("read_file"), ToolCategory::Read);
        assert_eq!(tool_category("bash"), ToolCategory::Command);
        // A word inside a longer one does not match: `rewrite` is not a write, and
        // nothing else claims it either, so it stays `other`.
        assert_eq!(tool_category("rewrite"), ToolCategory::Other);
        assert_eq!(tool_category("mystery"), ToolCategory::Other);
    }

    #[test]
    fn a_declared_category_wins_over_the_name() {
        // An adapter that says a call reads a file is believed, even when the name
        // would say otherwise.
        assert_eq!(category_of(Some("read"), "bash"), ToolCategory::Read);
        // A family kind says nothing about the category, so the name answers.
        assert_eq!(category_of(Some("mcp:awui"), "read_file"), ToolCategory::Read);
        assert_eq!(category_of(None, "write_file"), ToolCategory::Write);
    }

    #[test]
    fn an_mcp_name_names_its_server() {
        assert_eq!(mcp_server_of("mcp__awui-orchestrate__delegate_task").as_deref(), Some("awui-orchestrate"));
        assert_eq!(mcp_server_of("awui-r-abc123_render_html").as_deref(), Some("awui"));
        assert_eq!(mcp_server_of("read_file"), None);
    }

    #[test]
    fn the_row_family_prefers_the_more_specific_one() {
        // awui's own delegation is an agent call, not the MCP server's chip.
        assert_eq!(
            tool_kind_of(&item("mcp__awui-orchestrate__delegate_task", "other"), None),
            "agent"
        );
        // Another server's tool wears its monogram.
        assert_eq!(tool_kind_of(&item("mcp__github__create_issue", "other"), None), "mcp:github");
        // A plan is a plan, and a todo list is a todo.
        assert_eq!(tool_kind_of(&item("ExitPlanMode", "other"), None), "plan");
        assert_eq!(tool_kind_of(&item("todo_write", "other"), None), "todo");
        assert_eq!(tool_kind_of(&item("ask", "other"), None), "ask");
        // A settled command whose output is a runner's summary is a test run.
        assert_eq!(tool_kind_of(&item("bash", "command"), Some("test")), "test");
        assert_eq!(tool_kind_of(&item("bash", "command"), None), "command");
        // Everything else is its category.
        assert_eq!(tool_kind_of(&item("read_file", "read"), None), "read");
    }

    #[test]
    fn a_present_shape_beats_the_name() {
        let mut spawning = item("eval", "command");
        spawning["subagents"] = json!([{ "id": "r1" }]);
        assert_eq!(tool_kind_of(&spawning, None), "agent");

        let mut render = item("write", "write");
        render["htmlRender"] = json!({ "id": "p1" });
        assert_eq!(tool_kind_of(&render, None), "render");

        let mut script = item("codemode", "command");
        script["script"] = json!({ "calls": [] });
        assert_eq!(tool_kind_of(&script, None), "script");
    }

    #[test]
    fn only_a_plan_tool_hands_over_a_plan() {
        let args = json!({ "plan": "  1. do the thing\n2. check it  " });
        for name in ["ExitPlanMode", "exit_plan_mode", "plan_mode_complete"] {
            assert_eq!(
                plan_from_args(name, Some(&args)).as_deref(),
                Some("1. do the thing\n2. check it"),
                "{name}"
            );
        }
        // Another tool with a `plan` argument is not handing one over.
        assert_eq!(plan_from_args("bash", Some(&args)), None);
        // A plan call with no plan says nothing.
        assert_eq!(plan_from_args("ExitPlanMode", Some(&json!({ "plan": "   " }))), None);
        assert_eq!(plan_from_args("ExitPlanMode", None), None);
    }

    #[test]
    fn a_plan_from_a_result_is_bounded_like_an_argument() {
        let details = json!({ "plan": "the plan" });
        assert_eq!(plan_from_details(Some(&details)).as_deref(), Some("the plan"));
        assert_eq!(plan_from_details(Some(&json!({ "other": 1 }))), None);
        assert_eq!(plan_from_details(Some(&json!(["not", "an", "object"]))), None);
        let long = "x".repeat(MAX_PLAN_CHARS + 100);
        let cut = plan_from_details(Some(&json!({ "plan": long }))).expect("a plan");
        assert!(cut.ends_with("\n\n…"));
        assert!(cut.encode_utf16().count() < MAX_PLAN_CHARS + 10);
    }

    #[test]
    fn a_background_job_is_read_from_its_name_and_arguments() {
        assert_eq!(job_surface_of("bg_status", None), Some("list"));
        assert_eq!(job_surface_of("bg_task", Some(&json!({ "action": "status" }))), Some("list"));
        assert_eq!(job_surface_of("bg_task", Some(&json!({ "action": "spawn" }))), Some("start"));
        assert_eq!(job_surface_of("Bash", Some(&json!({ "run_in_background": true }))), Some("background"));
        assert_eq!(job_surface_of("Bash", Some(&json!({ "command": "ls" }))), None);
        assert_eq!(job_surface_of("TaskStop", None), Some("stop"));
    }
}
