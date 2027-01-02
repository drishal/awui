use super::*;
use crate::work::{CompareChoice, CompareRequest, RaceCleanupRequest, RaceWinnerRequest, compare_name_ok};
use serde_json::{Value, json};

fn request_with_body(request: Req, method: Method, path: &str, body: Value) {
    assert_eq!((request.method, request.path.as_str()), (method, path));
    assert_eq!(serde_json::from_str::<Value>(&request.body.unwrap()).unwrap(), body);
}

#[test]
fn compare_and_race_routes_match_the_server_and_escape_every_opaque_id() {
    let race_id = "race/one?#";
    let race = race(race_id);
    assert_eq!(race.method, Method::Get);
    assert_eq!(race.path, "/api/races/race%2Fone%3F%23");
    assert!(race.body.is_none());
    let request = CompareRequest {
        workspace_id: "ws-alpha".into(),
        name: "compare".into(),
        base: "HEAD".into(),
        prompt: "edit".into(),
        choices: vec![CompareChoice { harness_id: "fake".into(), model: Some("fake/echo".into()), thinking_level: Some("high".into()), extra: Default::default() }, CompareChoice { harness_id: "fake-b".into(), model: None, thinking_level: None, extra: Default::default() }],
        extra: Default::default(),
    };
    assert!(request.ready());
    // A default is left out, as the web leaves it out: the server's schema takes a model or none, never null.
    request_with_body(compare(&request).unwrap(), Method::Post, "/api/compare", json!({
        "workspaceId": "ws-alpha",
        "name": "compare",
        "base": "HEAD",
        "prompt": "edit",
        "choices": [
            { "harnessId": "fake", "model": "fake/echo", "thinkingLevel": "high" },
            { "harnessId": "fake-b" }
        ]
    }));
    request_with_body(race_winner(race_id, &RaceWinnerRequest { chat_id: "77777777-7777-4777-8777-777777777777".into(), mode: Some("apply".into()), extra: Default::default() }).unwrap(), Method::Post, "/api/races/race%2Fone%3F%23/winner", json!({
        "chatId": "77777777-7777-4777-8777-777777777777",
        "mode": "apply"
    }));
    // `mode: None` still serializes as null; the server reads only the `"apply"` word.
    request_with_body(race_winner(race_id, &RaceWinnerRequest { chat_id: "77777777-7777-4777-8777-777777777777".into(), mode: None, extra: Default::default() }).unwrap(), Method::Post, "/api/races/race%2Fone%3F%23/winner", json!({
        "chatId": "77777777-7777-4777-8777-777777777777",
        "mode": null
    }));
    request_with_body(race_cleanup(race_id, &RaceCleanupRequest { discard: vec!["88888888-8888-4888-8888-888888888888".into()], extra: Default::default() }).unwrap(), Method::Post, "/api/races/race%2Fone%3F%23/cleanup", json!({
        "discard": ["88888888-8888-4888-8888-888888888888"]
    }));
    request_with_body(race_cleanup(race_id, &RaceCleanupRequest::default()).unwrap(), Method::Post, "/api/races/race%2Fone%3F%23/cleanup", json!({ "discard": [] }));
}

#[test]
fn compare_name_ok_takes_the_same_word_the_server_and_dialog_use() {
    assert!(compare_name_ok("compare"));
    assert!(compare_name_ok("a"));
    assert!(compare_name_ok("try-2"));
    assert!((1..=64).contains(&"x".repeat(64).len()) && compare_name_ok(&"x".repeat(64)));
    assert!(!compare_name_ok(""));
    assert!(!compare_name_ok(&"x".repeat(65)));
    assert!(!compare_name_ok("-leading"));
    assert!(!compare_name_ok("UPPER"));
    assert!(!compare_name_ok("has space"));
    assert!(!compare_name_ok("has.dot"));
    assert!(!compare_name_ok("has_underscore"));
    assert!(!compare_name_ok("non-ascii-é"));
}

#[test]
fn ready_requires_two_to_eight_choices_and_non_empty_prompt_and_base() {
    let base = |choices: usize| CompareRequest {
        workspace_id: "ws".into(),
        name: "compare".into(),
        base: "HEAD".into(),
        prompt: "edit".into(),
        choices: (0..choices).map(|index| CompareChoice { harness_id: format!("h{index}"), model: None, thinking_level: None, extra: Default::default() }).collect(),
        extra: Default::default(),
    };
    assert!(!base(0).ready());
    assert!(!base(1).ready());
    assert!(base(2).ready());
    assert!(base(8).ready());
    assert!(!base(9).ready());
    let mut one_choice = base(2);
    one_choice.prompt = "  ".into();
    assert!(!one_choice.ready());
    one_choice.prompt = "edit".into();
    one_choice.base = "".into();
    assert!(!one_choice.ready());
    one_choice.base = "HEAD".into();
    one_choice.workspace_id = " ".into();
    assert!(!one_choice.ready());
}
