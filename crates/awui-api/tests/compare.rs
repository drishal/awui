//! Decode fixtures recorded against the Rust compare HTTP handlers. Dynamic ids and times are
//! fixed; the real handler words, the snapshot shape, the refusals and envelopes remain unchanged.

use awui_api::{ChatStatus, CompareResponse, Race, RaceCleanupResult, RaceMemberDiff, RaceMemberStatus, RaceWinnerResult, ToolDiff};
use serde_json::{Value, json};

fn fixture(name: &str) -> Value {
    let text = match name {
        "compare" => include_str!("fixtures/compare.json"),
        "race" => include_str!("fixtures/race.json"),
        "race-winner" => include_str!("fixtures/race-winner.json"),
        "race-cleanup" => include_str!("fixtures/race-cleanup.json"),
        "race-member-diff" => include_str!("fixtures/race-member-diff.json"),
        _ => panic!("unknown compare fixture {name}"),
    };
    serde_json::from_str(text).unwrap()
}

#[test]
fn recorded_compare_keeps_the_snapshot_trees_errors_and_future_fields() {
    let response: CompareResponse = serde_json::from_value(fixture("compare")).unwrap();
    assert_eq!(response.race_id.as_deref(), Some("66666666-6666-4666-8666-666666666666"));
    assert_eq!(response.extra["futureEnvelopeField"], "kept");
    let started = &response.results[0];
    assert_eq!(started.harness_id, "fake");
    assert_eq!(started.tree.as_ref().unwrap().branch, "awui/compare-fake-1a2b");
    assert_eq!(started.workspace.as_ref().unwrap().id, "ws-alpha");
    assert_eq!(started.snapshot.as_ref().unwrap().chat_id, "77777777-7777-4777-8777-777777777777");
    assert_eq!(started.snapshot.as_ref().unwrap().status, ChatStatus::Running);
    assert_eq!(started.error, None);
    assert_eq!(started.extra["futureOutcomeField"], json!(true));
    let refused = &response.results[1];
    assert_eq!(refused.harness_id, "fake-b");
    assert_eq!(refused.tree, None);
    assert_eq!(refused.snapshot, None);
    assert_eq!(refused.error.as_deref(), Some("fatal: invalid reference: no-such-ref"));
}

#[test]
fn recorded_race_and_its_winner_view_decode_without_losing_open_scalars() {
    let race: Race = serde_json::from_value(fixture("race")).unwrap();
    assert_eq!(race.id, "66666666-6666-4666-8666-666666666666");
    assert_eq!(race.winner_chat_id.as_deref(), Some("77777777-7777-4777-8777-777777777777"));
    assert_eq!(race.members[0].status, Some(RaceMemberStatus::Running));
    assert_eq!(race.members[0].added, Some(3));
    assert_eq!(race.members[0].answer.as_deref(), Some("Echo: edit"));
    assert_eq!(race.members[0].files.as_ref().unwrap()[0].path, "src/a.ts");
    assert_eq!(race.extra["futureRaceField"], json!({"kept": true}));

    let winner: RaceWinnerResult = serde_json::from_value(fixture("race-winner")).unwrap();
    assert_eq!(winner.mode, "keep");
    assert!(!winner.applied);
    assert!(winner.instructions.contains("kept in its worktree"));
    assert_eq!(winner.race.members.len(), 2);
    assert_eq!(winner.race.members[1].status, Some(RaceMemberStatus::Settled));
    assert_eq!(winner.race.members[1].unmerged, Some(2));
    assert_eq!(winner.extra["futureWinnerField"], "kept");
}

#[test]
fn recorded_cleanup_keeps_each_losers_removal_reason_and_future_fields() {
    let cleanup: RaceCleanupResult = serde_json::from_value(fixture("race-cleanup")).unwrap();
    assert_eq!(cleanup.race.cleaned_at, Some(1765000001000));
    assert_eq!(cleanup.results.len(), 2);
    let gone = &cleanup.results[0];
    assert_eq!(gone.chat_id, "88888888-8888-4888-8888-888888888888");
    assert!(gone.removed);
    assert!(gone.branch_removed);
    assert_eq!(gone.reason, None);
    assert_eq!(gone.extra["futureMemberField"], json!(true));
    let kept = &cleanup.results[1];
    assert!(!kept.removed);
    assert!(!kept.branch_removed);
    assert_eq!(kept.reason.as_deref(), Some("uncommitted"));
    assert_eq!(cleanup.extra["futureCleanupField"], "kept");
}

#[test]
fn recorded_member_diff_decodes_the_bounded_rows_and_keeps_future_fields() {
    let diff: RaceMemberDiff = serde_json::from_value(fixture("race-member-diff")).unwrap();
    assert_eq!(diff.path, "src/a.ts");
    let tool = diff.diff.as_ref().unwrap();
    assert_eq!(tool.added, 2);
    assert_eq!(tool.removed, 1);
    assert_eq!(tool.lines[0].kind, "hunk");
    assert_eq!(tool.lines[2].kind, "del");
    assert_eq!(tool.lines[2].line, Some(2));
    assert_eq!(tool.lines[3].kind, "add");
    assert_eq!(diff.extra["futureDiffField"], json!({"kept": true}));

    // The handler answers `diff: null` when the file has no change against the fork point.
    let unchanged: RaceMemberDiff = serde_json::from_value(json!({"path": "src/b.ts", "diff": null})).unwrap();
    assert_eq!(unchanged.diff, None::<ToolDiff>);
    assert_eq!(unchanged.path, "src/b.ts");
}
