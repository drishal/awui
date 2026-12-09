//! `src/web/draft-images.ts` against `awui_view::draft_images`.
mod common;
use awui_view::draft_images::DraftImages;
use awui_view::images::PendingImage;
use common::check;
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "lowercase")]
enum Op {
    Save { chat: String, images: Vec<PendingImage> },
    Get { chat: String },
    Forget,
}

#[test]
fn draft_images_answers_as_the_web_does() {
    check("draft-images", |fun, args| {
        Some(match fun {
            "run" => {
                let ops: Vec<Op> = serde_json::from_value(args.first().cloned().unwrap_or(Value::Null)).unwrap();
                let mut drafts = DraftImages::new();
                let mut out = Vec::new();
                for op in ops {
                    out.push(match op {
                        Op::Save { chat, images } => { drafts.save_draft_images(&chat, images); json!({"op": "save", "chat": chat, "out": null}) }
                        Op::Get { chat } => {
                            let ids: Vec<f64> = drafts.draft_images(&chat).iter().map(|image| image.id).collect();
                            json!({"op": "get", "chat": chat, "out": ids})
                        }
                        Op::Forget => { drafts.forget_draft_images(); json!({"op": "forget", "out": null}) }
                    });
                }
                json!(out)
            }
            _ => return None,
        })
    });
}
