//! `src/web/turn-time.ts` against `awui_view::turn_time`, with fixed UTC locale cases and turn timing data.
mod common;
use awui_view::{turn_time, turns::Turn};
use common::{arg, num, str};
use serde_json::{json};

#[test]
fn turn_time_answers_as_the_web_does() {
    common::check("turn-time", |fun, args| {
        Some(match fun {
            "formatWhen" => json!(turn_time::format_when_offsets(num(args, 0), num(args, 1), num(args, 3), num(args, 4), str(args, 5))),
            "formatFullWhen" => json!(turn_time::format_full_when(num(args, 0), num(args, 2), str(args, 1), args[3].as_bool().unwrap())),
            "formatSpan" => json!(turn_time::format_span(num(args, 0))),
            "turnTiming" => json!(turn_time::turn_timing(&arg::<Turn>(args, 0), arg::<Option<turn_time::TurnTokens>>(args, 1))),
            "timingLabel" => json!(turn_time::timing_label(&arg::<turn_time::TurnTiming>(args, 0))),
            _ => return None,
        })
    });
}
