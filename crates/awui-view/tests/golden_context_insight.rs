//! `src/web/context-insight.ts` against `awui_view::context_insight`.
mod common;
use awui_view::context_insight;
use common::{arg, check};
use serde_json::{json, Value};

#[test]
fn context_insight_answers_as_the_web_does() {
    check("context-insight", |fun, args| match fun {
        "delegatedUsage" => Some(context_insight::delegated_usage(&arg::<Vec<awui_client::DelegatedTask>>(args, 0)).map(|report| json!({
            "children": report.children,
            "tokens": report.tokens,
            "cachedInput": report.cached_input,
            "childSessionIds": report.child_session_ids,
        })).unwrap_or(Value::Null)),
        _ => None,
    });
}
