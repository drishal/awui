//! `src/web/race-words.ts` against `awui_view::race`.
mod common;
use awui_view::race;
use common::{arg, check, str};
use serde_json::{json, Value};

#[test]
fn race_words_answer_as_the_web_does() {
    check("race-words", |fun, args| {
        Some(match fun {
            "statusWord" => json!(race::status_word(Some(&arg::<awui_client::RaceMemberStatus>(args, 0)))),
            "loserState" => json!(race::loser_state(&arg::<awui_client::RaceMember>(args, 0))),
            "cleanupWord" => json!(race::cleanup_word(args.first().and_then(Value::as_str))),
            "memberLabels" => json!(race::member_labels(&arg::<Vec<awui_client::RaceMember>>(args, 0), &arg::<Vec<String>>(args, 1))),
            _ => return None,
        })
    });
}

#[test]
fn str_helper_reads_strings() {
    assert_eq!(str(&[json!("x")], 0), "x");
}
