//! `src/web/context-tone.ts` against `awui_view::context_tone`.
mod common;
use awui_view::context_tone::{self, ContextTone};
use common::{arg, check, num};
use serde_json::json;

#[test]
fn context_tone_answers_as_the_web_does() {
    check("context-tone", |fun, args| {
        Some(match fun {
            "contextTone" => json!(match context_tone::context_tone(num(args, 0)) {
                ContextTone::Ok => "ok",
                ContextTone::Warn => "warn",
                ContextTone::Danger => "danger",
            }),
            "hasContextFigure" => {
                let context = args.first().and_then(serde_json::Value::as_object).map(|value| serde_json::from_value::<awui_client::ContextUsage>(serde_json::Value::Object(value.clone())).ok()).flatten();
                json!(context_tone::has_context_figure(context.as_ref()))
            }
            "ringPercent" => json!(context_tone::ring_percent(num(args, 0))),
            "warnPercent" => json!(context_tone::CONTEXT_WARN_PERCENT),
            "dangerPercent" => json!(context_tone::CONTEXT_DANGER_PERCENT),
            _ => return None,
        })
    });
}
