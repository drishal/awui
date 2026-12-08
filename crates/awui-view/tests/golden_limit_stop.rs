//! `src/shared/limit-stop.ts` against `awui_view::limit_stop`.
mod common;
use awui_view::{limit_stop, turns::ChatItem, usage::UsageLimitsInput};
use common::{arg, check, num, str};
use serde_json::json;

#[test]
fn limit_stop_answers_as_the_web_does() {
    check("limit-stop", |fun, args| {
        Some(match fun {
            "resetFromText" => json!(limit_stop::reset_from_text(str(args, 0), num(args, 1), num(args, 2), num(args, 3))),
            "limitResetAt" => json!(limit_stop::limit_reset_at(if args[0].is_null() { None } else { Some(arg::<UsageLimitsInput>(args, 0)) }.as_ref(), num(args, 1), args.get(2).and_then(serde_json::Value::as_str))),
            "limitStop" => json!(limit_stop::limit_stop(&arg::<Vec<ChatItem>>(args, 0), arg(args, 1), if args[2].is_null() { None } else { Some(arg::<UsageLimitsInput>(args, 2)) }.as_ref(), str(args, 3), num(args, 4), num(args, 5), num(args, 6))),
            _ => return None,
        })
    });
}
