use super::*;
use crate::{PrDraftRequest, PrRepairRequest, PrWatchRequest};
use serde_json::{Value, json};

fn request_with_body(request: Req, method: Method, path: &str, body: Value) {
    assert_eq!((request.method, request.path.as_str()), (method, path));
    assert_eq!(
        serde_json::from_str::<Value>(&request.body.unwrap()).unwrap(),
        body
    );
}

#[test]
fn pr_routes_match_the_server_and_escape_every_opaque_id() {
    let workspace = "proj/one?#";
    let chat = "chat/one?#";
    let tour = pr_tour(workspace, 42, true);
    assert_eq!(tour.method, Method::Get);
    assert_eq!(tour.path, "/api/workspaces/proj%2Fone%3F%23/pr-tour");
    assert_eq!(
        tour.query,
        [
            ("pr".into(), "42".into()),
            ("regenerate".into(), "true".into())
        ]
    );
    assert!(tour.body.is_none());
    assert_eq!(pr_tour(workspace, 42, false).query[1].1, "false");
    let watches = pr_watches(chat);
    assert_eq!(
        (watches.method, watches.path.as_str()),
        (Method::Get, "/api/chats/chat%2Fone%3F%23/pr-watches")
    );
    assert!(watches.body.is_none());
    request_with_body(
        pr_draft(
            chat,
            &PrDraftRequest {
                base: "origin/main".into(),
            },
        )
        .unwrap(),
        Method::Post,
        "/api/chats/chat%2Fone%3F%23/pr-draft",
        json!({"base":"origin/main"}),
    );
    request_with_body(
        pr_watch(
            chat,
            &PrWatchRequest {
                url: "https://github.com/example/repo/pull/42".into(),
            },
        )
        .unwrap(),
        Method::Post,
        "/api/chats/chat%2Fone%3F%23/pr-watch",
        json!({"url":"https://github.com/example/repo/pull/42"}),
    );
    request_with_body(
        pr_unwatch(
            chat,
            &PrWatchRequest {
                url: "https://github.com/example/repo/pull/42/".into(),
            },
        )
        .unwrap(),
        Method::Delete,
        "/api/chats/chat%2Fone%3F%23/pr-watch",
        json!({"url":"https://github.com/example/repo/pull/42/"}),
    );
    request_with_body(
        pr_repair(
            workspace,
            &PrRepairRequest {
                url: "https://github.com/example/repo/pull/42".into(),
                harness_id: "fake".into(),
            },
        )
        .unwrap(),
        Method::Post,
        "/api/workspaces/proj%2Fone%3F%23/pr-repair",
        json!({"url":"https://github.com/example/repo/pull/42","harnessId":"fake"}),
    );
}
