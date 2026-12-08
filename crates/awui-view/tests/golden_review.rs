//! `src/web/review.ts` and its `src/shared/review.ts` re-exports against `awui_view::review`.
mod common;
use awui_client::{ReviewAnchor, ReviewThread};
use awui_view::review::{self, FileChanges, LineOrigin};
use awui_view::turns::ChatItem;
use common::{arg, check, num, str};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

fn strings(value: &Value) -> BTreeSet<String> { value.as_array().unwrap().iter().filter_map(|entry| entry.as_str().map(str::to_string)).collect() }
fn present(args: &[Value]) -> Option<BTreeMap<String, BTreeSet<String>>> {
    args.get(1).and_then(Value::as_object).map(|rows| rows.iter().map(|(path, values)| (path.clone(), strings(values))).collect())
}

#[test]
fn review_answers_as_the_web_does() {
    check("review", |fun, args| {
        Some(match fun {
            "collectChanges" => json!(review::collect_changes(&arg::<Vec<ChatItem>>(args, 0), str(args, 1))),
            "commentKey" => json!(review::comment_key(str(args, 0), num(args, 1) as usize)),
            "hashLine" => json!(review::hash_line(str(args, 0))),
            "anchorOf" => json!(review::anchor_of(str(args, 0), &arg(args, 1))),
            "buildLineIndex" => json!(review::build_line_index(&arg::<Vec<FileChanges>>(args, 0))),
            "reanchor" => match review::reanchor(&arg::<ReviewAnchor>(args, 0), &review::build_line_index(&arg::<Vec<FileChanges>>(args, 1))) {
                review::Reanchor::Stale => Value::String("stale".into()),
                review::Reanchor::Located { line } => json!({ "line": line }),
            },
            "placeThreads" => json!(review::place_threads(&arg::<Vec<FileChanges>>(args, 0), &arg::<Vec<ReviewThread>>(args, 1))),
            "batchPrompt" => {
                let stale = args.get(1).map(strings);
                json!(review::batch_prompt(&arg::<Vec<ReviewThread>>(args, 0), stale.as_ref()))
            }
            "attributeLines" => json!(review::attribute_lines(&arg::<Vec<FileChanges>>(args, 0), present(args).as_ref())),
            "agentHashes" => json!(review::agent_hashes(&arg::<Vec<FileChanges>>(args, 0))),
            "groupMarks" => {
                let marks: BTreeMap<String, LineOrigin> = arg(args, 1);
                json!(review::group_marks(&arg::<Vec<FileChanges>>(args, 0), &marks))
            }
            "pinMoves" => json!(review::pin_moves(&arg::<Vec<FileChanges>>(args, 0), &arg::<Vec<ReviewThread>>(args, 1))),
            _ => return None,
        })
    });
}
