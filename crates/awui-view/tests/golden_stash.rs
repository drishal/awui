//! `src/web/stash.ts` against `awui_view::stash`.
mod common;
use awui_view::stash as s;
use common::{arg, check, num};
use serde_json::json;

#[test]
fn stash_answers_as_the_web_does() {
    check("stash", |fun, args| Some(match fun {
        "stashDraft" => {
            let mut counter = num(args, 3) as u64;
            let entries = s::stash_draft(&arg::<Vec<s::StashEntry>>(args, 0), &arg::<s::StashDraft>(args, 1), num(args, 2) as i64, &mut counter);
            json!({ "entries": entries, "counter": counter })
        }
        "takeFromStash" => json!(s::take_from_stash(&arg::<Vec<s::StashEntry>>(args, 0), common::str(args, 1))),
        _ => return None,
    }));
}
