//! `src/web/worktree-seed.ts` against `awui_view::worktree_seed`.
mod common;
use awui_view::worktree_seed;
use common::{arg, check};
use serde_json::json;

#[test]
fn worktree_seed_answers_as_the_web_does() {
    check("worktree-seed", |fun, args| match fun {
        "worktreeSeedSummary" => Some(json!(worktree_seed::worktree_seed_summary(&arg(args, 0)))),
        _ => None,
    });
}
