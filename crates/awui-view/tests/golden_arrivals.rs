//! `src/web/arrivals.ts` against `awui_view::arrivals`.
mod common;
use awui_view::arrivals::Arrivals;
use common::{check, num, str};
use serde::Deserialize;
use serde_json::json;

#[derive(Deserialize)]
struct Step { chat: String, ids: Vec<String>, now: f64, same: Option<bool> }

#[test]
fn arrivals_answers_as_the_web_does() {
    check("arrivals", |fun, args| {
        Some(match fun {
            "arrivals" => {
                let steps: Vec<Step> = serde_json::from_value(args[0].clone()).unwrap();
                let mut tracker = Arrivals::new();
                let mut revision = 0;
                let mut prior_revision = 0;
                for step in steps {
                    if step.same == Some(true) { revision = prior_revision; }
                    prior_revision = revision;
                    tracker.update(&step.chat, &step.ids, revision, step.now);
                    revision += 1;
                }
                json!(tracker.is_fresh(str(args, 1), num(args, 2)))
            }
            _ => return None,
        })
    });
}
