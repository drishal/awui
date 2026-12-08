//! `src/web/hold.ts` against `awui_view::hold`.
mod common;
use awui_view::hold::make_hold;
use common::{check};
use serde_json::{json, Value};

#[test]
fn hold_answers_as_the_web_does() {
    check("hold", |fun, args| {
        Some(match fun {
            "run" => {
                let script = &args[0];
                let mut h = make_hold(script["ms"].as_f64().unwrap());
                let mut out = Vec::new();
                for action in script["actions"].as_array().unwrap() {
                    let kind = action[0].as_str().unwrap();
                    let at = action[1].as_f64().unwrap_or(0.0);
                    out.push(match kind {
                        "down" => { h.down(at); json!(h.holding()) }
                        "tick" => { let progress = h.tick(at).progress; if progress.is_nan() { Value::Null } else { json!(progress) } },
                        "up" => { h.up(); json!(h.holding()) }
                        "cancel" => { h.cancel(); json!(h.holding()) }
                        _ => Value::Null,
                    });
                }
                Value::Array(out)
            }
            _ => return None,
        })
    });
}
