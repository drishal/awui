//! `src/web/working-phase.ts` against `awui_view::working_phase`.
mod common;
use awui_view::{turns::Turn, working_phase};
use common::{arg, num, str};
use serde_json::{json, Value};

#[test]
fn working_phase_answers_as_the_web_does() {
    common::check("working-phase", |fun, args| {
        let turn = || arg::<Turn>(args, 0);
        Some(match fun {
            "waitingOnYou" => json!(working_phase::waiting_on_you(&turn())),
            "workingPhase" => json!(working_phase::working_phase(&turn(), str(args, 1))),
            "phaseDelay" => json!(working_phase::phase_delay(num(args, 0), num(args, 1), args.get(2).and_then(Value::as_f64).unwrap_or(working_phase::PHASE_HOLD_MS))),
            _ => return None,
        })
    });
}
