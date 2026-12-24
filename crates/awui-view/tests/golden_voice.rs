//! `src/web/voice.ts` against `awui_view::voice`.
mod common;
use awui_view::voice;
use common::{check, num, str};
use serde_json::json;

#[test]
fn voice_answers_as_the_web_does() {
    check("voice", |fun, args| {
        Some(match fun {
            "voiceElapsed" => json!(voice::voice_elapsed(num(args, 0))),
            "insertVoice" => {
                let joined = voice::insert_voice(str(args, 0), num(args, 1) as usize, str(args, 2));
                json!({ "text": joined.text, "caret": joined.caret })
            }
            _ => return None,
        })
    });
}
