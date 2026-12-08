//! `src/web/start-screen.ts` against `awui_view::start_screen`.
mod common;
use awui_view::start_screen::{self, StartSetup};
use common::{arg, check, num};
use serde_json::json;

#[test]
fn start_screen_answers_as_the_web_does() {
    check("start-screen", |fun, args| {
        let setup = || arg::<StartSetup>(args, 0);
        Some(match fun {
            "startHeading" => json!(start_screen::start_heading(&setup())),
            "startExamples" => json!(start_screen::start_examples(args[0].as_str())),
            "startSendBlocked" => json!(start_screen::start_send_blocked(&setup())),
            "startAction" => json!(start_screen::start_action(&setup())),
            "recentForChip" => json!(start_screen::recent_for_chip(&arg::<Vec<String>>(args, 0), args[1].as_str(), args.get(2).and_then(serde_json::Value::as_u64).map_or(6, |limit| limit as usize))),
            "startSetup" => json!(start_screen::start_setup(arg(args, 0), arg(args, 1), arg(args, 2), arg(args, 3), num(args, 4), args[5].as_bool().unwrap())),
            _ => return None,
        })
    });
}
