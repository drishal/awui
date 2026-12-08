//! Decode fixtures recorded by the Rust PR HTTP tests. Dynamic ids and times are fixed;
//! the real checks, diff rows, refusals, envelopes and writer names remain unchanged.

use awui_api::{
    GithubCheckState, PrDraft, PrDraftRefusal, PrRepairCreated, PrTourGuide, PrWatchCreated,
    PrWatchRemoved, PrWatches,
};
use serde_json::{Value, json};

fn fixture(name: &str) -> Value {
    let text = match name {
        "tour" => include_str!("fixtures/pr-tour.json"),
        "draft" => include_str!("fixtures/pr-draft.json"),
        "draft-refusal" => include_str!("fixtures/pr-draft-refusal.json"),
        "watches" => include_str!("fixtures/pr-watches.json"),
        "watch" => include_str!("fixtures/pr-watch.json"),
        "unwatch" => include_str!("fixtures/pr-unwatch.json"),
        "repair" => include_str!("fixtures/pr-repair.json"),
        _ => panic!("unknown PR fixture {name}"),
    };
    serde_json::from_str(text).unwrap()
}

#[test]
fn recorded_tour_keeps_order_diffs_staleness_and_future_fields() {
    let guide: PrTourGuide = serde_json::from_value(fixture("tour")).unwrap();
    assert!(guide.stale);
    assert_eq!(guide.tour.pr, 42);
    assert_eq!(guide.tour.title, "Ordered auth work");
    assert_eq!(
        guide
            .tour
            .files
            .iter()
            .map(|file| file.path.as_str())
            .collect::<Vec<_>>(),
        [
            "src/core.ts",
            "tests/core.spec.ts",
            "dist/core.js",
            "package-lock.json",
            "tsconfig.json"
        ]
    );
    assert_eq!(guide.tour.files[0].bucket, "source");
    assert_eq!(guide.tour.files[0].diff.as_ref().unwrap().added, 1);
    assert_eq!(
        guide.tour.files[0].diff.as_ref().unwrap().lines[1].line,
        Some(1)
    );
    assert_eq!(guide.tour.files[0].extra["futureFileField"], true);
    assert_eq!(guide.tour.extra["futureTourField"], json!({"kept":true}));
    assert_eq!(guide.extra["futureGuideField"], true);
    let round_trip = serde_json::to_value(guide).unwrap();
    assert_eq!(round_trip["tour"]["files"][0]["futureFileField"], true);
}

#[test]
fn draft_and_writer_refusal_remain_distinct_outcomes() {
    let draft: PrDraft = serde_json::from_value(fixture("draft")).unwrap();
    assert_eq!(draft.title, "Describe the work on greeting");
    assert!(draft.body.contains("## Testing"));
    assert_eq!(draft.writer.harness_name, "Fake");
    assert_eq!(draft.writer.model.as_deref(), Some("fake/echo"));
    assert_eq!(draft.base.as_deref(), Some("main"));
    assert!(!draft.diff_cut);
    assert_eq!(draft.extra["futureDraftField"], true);
    assert_eq!(draft.writer.extra["futureWriterField"], true);

    let refusal: PrDraftRefusal = serde_json::from_value(fixture("draft-refusal")).unwrap();
    assert_eq!(refusal.code, "writer_unavailable");
    assert_eq!(refusal.error, "Codex cannot write a pull request read-only");
    assert_eq!(refusal.extra["futureRefusalField"], true);
}

#[test]
fn watch_list_creation_removal_and_snapshot_decode_their_real_fields() {
    let list: PrWatches = serde_json::from_value(fixture("watches")).unwrap();
    let watch = &list.watches[0];
    assert_eq!(watch.native_id, "fake:11111111-1111-4111-8111-111111111111");
    assert_eq!(watch.last_snapshot.state, "OPEN");
    assert_eq!(
        watch.last_snapshot.checks[0].state,
        GithubCheckState::Other("failure".into())
    );
    assert_eq!(
        watch.last_snapshot.failing_runs[0].run_id.as_deref(),
        Some("931")
    );
    assert_eq!(watch.last_snapshot.review_excerpts, ["reviewer: First one"]);
    assert_eq!(watch.extra["futureWatchField"], true);
    assert_eq!(list.extra["futureListField"], true);
    assert_eq!(watch.last_snapshot.extra["futureSnapshotField"], true);
    assert_eq!(
        watch.last_snapshot.failing_runs[0].extra["futureRunField"],
        true
    );
    assert_eq!(
        serde_json::to_value(watch).unwrap()["lastSnapshot"]["failingRuns"][0]["futureRunField"],
        true
    );

    let created: PrWatchCreated = serde_json::from_value(fixture("watch")).unwrap();
    assert_eq!(created.watch.title, "Fix the integration race");
    assert_eq!(created.watch.delivered_count, 0);
    assert_eq!(created.extra["futureCreationField"], true);
    let removed: PrWatchRemoved = serde_json::from_value(fixture("unwatch")).unwrap();
    assert!(removed.removed);
    assert_eq!(removed.extra["futureRemovalField"], true);
}

#[test]
fn repair_unwraps_a_full_new_chat_without_losing_envelope_fields() {
    let repair: PrRepairCreated = serde_json::from_value(fixture("repair")).unwrap();
    assert_eq!(repair.chat.chat_id, "22222222-2222-4222-8222-222222222222");
    assert_eq!(repair.chat.harness_id, "fake");
    assert!(repair.chat.items.iter().any(|item| matches!(item, awui_api::ChatItem::User(user) if user.text.contains("required verification"))));
    assert_eq!(repair.extra["futureRepairField"], true);
}
