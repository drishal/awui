//! The list fixture is a recorded `pr-stack` response, with dynamic ids fixed afterward.
//! Create and merge shapes exercise the same core records through their HTTP envelopes.

use awui_api::{PrStackCreated, PrStackMerged, PrStacks};
use serde_json::{Value, json};

fn stack() -> awui_api::PrStack {
    let list: PrStacks = serde_json::from_str(include_str!("fixtures/pr-stack.json")).unwrap();
    assert_eq!(list.extra["futureListField"], true);
    list.stacks.into_iter().next().unwrap()
}

#[test]
fn recorded_stack_keeps_layer_order_checks_and_future_fields() {
    let stack = stack();
    assert_eq!(stack.id, "14ee8887-96af-a24d-db9b-0de4a512fab4");
    assert_eq!(stack.created_at, 1_796_739_459_471);
    assert_eq!(stack.layers.iter().map(|layer| layer.pr).collect::<Vec<_>>(), [105, 104, 103]);
    assert_eq!(stack.layers[0].base_branch, "layer-2");
    assert_eq!(stack.layers[2].base_branch, "main");
    assert_eq!(stack.layers[0].worktree_id.as_deref(), Some("checkout-105"));
    assert_eq!(stack.layers[0].checks[0].state, awui_api::GithubCheckState::Pass);
    assert_eq!(stack.layers[0].extra["futureLayerField"], true);
    assert_eq!(stack.extra["futureStackField"], json!({"kept":true}));
    let round_trip = serde_json::to_value(&stack).unwrap();
    assert_eq!(round_trip["layers"][0]["futureLayerField"], true);
    assert_eq!(round_trip["futureStackField"], json!({"kept":true}));
}

#[test]
fn create_and_merge_envelopes_keep_refusals_and_optional_merge_progress() {
    let created: PrStackCreated = serde_json::from_value(json!({
        "stack": stack(),
        "layer": stack().layers[0],
        "futureCreationField": true
    })).unwrap();
    assert_eq!(created.layer.pr, 105);
    assert_eq!(created.stack.layers.len(), 3);
    assert_eq!(created.extra["futureCreationField"], true);

    let mut refreshed = stack();
    refreshed.layers[2].state = "MERGED".into();
    refreshed.layers[1].state = "MERGED".into();
    refreshed.merged_through = Some(104);
    refreshed.merged_at = Some(1_796_739_460_000);
    let merged: PrStackMerged = serde_json::from_value(json!({
        "stack": refreshed,
        "mergedThrough": 104,
        "refusal": {"pr":105,"message":"Pull request 105 is not mergeable: required checks are failing","futureRefusalField":true},
        "archiveRefusals": [{"pr":103,"message":"Commit or resolve this worktree's changes before pruning"}],
        "futureMergeField": true
    })).unwrap();
    assert_eq!(merged.merged_through, Some(104));
    assert_eq!(merged.refusal.as_ref().unwrap().pr, 105);
    assert_eq!(merged.refusal.as_ref().unwrap().extra["futureRefusalField"], true);
    assert_eq!(merged.archive_refusals[0].pr, 103);
    assert_eq!(merged.stack.layers[2].state, "MERGED");
    assert_eq!(merged.stack.merged_at, Some(1_796_739_460_000));
    assert_eq!(merged.extra["futureMergeField"], true);

    let untouched: PrStackMerged = serde_json::from_value(json!({
        "stack": stack(), "mergedThrough": Value::Null, "refusal": Value::Null, "archiveRefusals": []
    })).unwrap();
    assert_eq!(untouched.merged_through, None);
    assert_eq!(untouched.refusal, None);
}
