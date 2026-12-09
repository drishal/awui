//! Request-shape tests for the sidebar's read-only searches and reversible session writes.
use crate::{Method, ProjectSearch, SessionMarkChange, SessionMarkState, SessionPreview, endpoints};
use serde_json::{Value, json};

#[test]
fn searches_bind_ids_to_the_query_without_a_second_path() {
    let search = endpoints::session_search("sidebar stale", Some("pi"));
    assert_eq!(search.path, "/api/sessions/search");
    assert_eq!(search.query, [("q".into(), "sidebar stale".into()), ("harnessId".into(), "pi".into())]);
    let project = endpoints::project_search("workspace/a", "deadlock", true);
    assert_eq!(project.path, "/api/workspaces/workspace%2Fa/search");
    assert_eq!(project.query, [("q".into(), "deadlock".into()), ("case".into(), "1".into())]);
    let preview: SessionPreview = crate::decode(crate::Response { status: 200, body: br#"{"prompt":"search","answer":"done","turns":2,"files":[]}"#.to_vec() }).unwrap();
    assert_eq!(preview.answer.as_deref(), Some("done"));
}

#[test]
fn a_wake_is_an_explicit_null_and_a_mark_response_keeps_read_only_facts() {
    let wake = endpoints::session_marks("h:session", &SessionMarkChange { snoozed_until: Some(None), ..Default::default() }).unwrap();
    assert_eq!(wake.method, Method::Post);
    assert_eq!(serde_json::from_str::<Value>(wake.body.as_deref().unwrap()).unwrap(), json!({"sessionId": "h:session", "snoozedUntil": null}));
    let bulk = endpoints::bulk_session_marks(&["a".into(), "b".into()], &SessionMarkChange { unread: Some(false), replace: Some(true), ..Default::default() }).unwrap();
    assert_eq!(serde_json::from_str::<Value>(bulk.body.as_deref().unwrap()).unwrap(), json!({"ids":["a","b"],"replace":true,"unread":false}));
    let mark: SessionMarkState = crate::decode(crate::Response { status: 200, body: br#"{"pinned":true,"parked":true,"inbox":true}"#.to_vec() }).unwrap();
    assert_eq!(mark.parked, Some(true));
    assert_eq!(mark.inbox, Some(true));
    let order = endpoints::session_order("pi", "workspace", &["pi:one".into()]).unwrap();
    assert_eq!(serde_json::from_str::<Value>(order.body.as_deref().unwrap()).unwrap(), json!({"harnessId":"pi","ids":["pi:one"],"workspaceId":"workspace"}));
    assert!(endpoints::bulk_session_marks(&[], &SessionMarkChange::default()).is_err());
}

#[test]
fn search_answers_decode_hits_and_refusals() {
    let result: crate::ChatSearch = crate::decode(crate::Response { status: 200, body: br#"{"results":[{"session":{"id":"pi:one","harnessId":"pi","title":"one","workspaceId":"w"},"hits":[{"kind":"answer","turn":1,"snippet":"fixed","ranges":[[0,5]]}],"more":0,"contentAvailable":true}],"workspaces":[],"scanned":1,"total":2,"truncated":false,"titularOnly":1,"failed":0,"content":1}"#.to_vec() }).unwrap();
    assert_eq!(result.results[0].hits[0].snippet, "fixed");
    assert_eq!(result.results[0].session["harnessId"], "pi");
    let project: ProjectSearch = crate::decode(crate::Response { status: 200, body: br#"{"matches":[{"path":"src/main.rs","line":31,"text":"match"}],"truncated":false}"#.to_vec() }).unwrap();
    assert_eq!(project.matches[0].line, 31);
}
