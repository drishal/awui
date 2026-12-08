//! `src/web/session-preview.ts` against `awui_view::session_preview`.
mod common;
use awui_view::session_preview::{self, SessionPreview};
use common::{arg, check};
use serde_json::json;

#[test]
fn session_preview_answers_as_the_web_does() {
    check("session-preview", |fun, args| {
        Some(match fun {
            "previewLine" => json!(session_preview::preview_line(args.get(0).filter(|v| !v.is_null()).map(|_| arg::<SessionPreview>(args, 0)).as_ref())),
            "sessionPreview" => {
                let session = &args[0];
                json!([session_preview::preview_key(session["id"].as_str().unwrap_or_default(), session["updatedAt"].as_str()), SessionPreview::default()])
            }
            "cacheTrace" => {
                let mut cache = Vec::new();
                let trace: Vec<_> = (0..201).map(|i| {
                    let result = session_preview::preview_fetch(&mut cache, &format!("s@{i}"), Some(SessionPreview::default()));
                    json!([result.key, result.value])
                }).collect();
                json!(trace)
            }
            _ => return None,
        })
    });
}
