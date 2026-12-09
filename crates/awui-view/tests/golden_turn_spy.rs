//! `src/web/turn-spy.ts`'s pure decision against `awui_view::turn_spy`.
mod common;
use awui_view::turn_spy;
use common::{check, num};
use serde_json::json;

#[test]
fn turn_spy_answers_as_the_web_does() {
    check("turn-spy", |fun, args| {
        Some(match fun {
            "activeTurn" => {
                let turns: Vec<(String, f64)> = serde_json::from_value(args.get(1).cloned().unwrap_or(serde_json::Value::Null)).unwrap();
                json!(turn_spy::active_turn(num(args, 0), &turns))
            }
            _ => return None,
        })
    });
}
