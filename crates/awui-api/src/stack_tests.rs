use super::*;
use crate::{PrStackCreateRequest, PrStackMergeRequest};

#[test]
fn stack_routes_match_the_server_and_escape_every_opaque_id() {
    let workspace = "proj/one?#";
    let stack = "stack/one?#";
    let request = pr_stacks(workspace);
    assert_eq!((request.method, request.path.as_str()), (Method::Get, "/api/workspaces/proj%2Fone%3F%23/pr-stack"));
    assert!(request.body.is_none());

    let base = PrStackCreateRequest {
        above: None,
        base: Some("main".into()),
        title: "Bottom layer".into(),
        body: String::new(),
        push: false,
    };
    let create = pr_stack_create(workspace, &base).unwrap();
    assert_eq!((create.method, create.path.as_str()), (Method::Post, "/api/workspaces/proj%2Fone%3F%23/pr-stack"));
    assert_eq!(serde_json::from_str::<Value>(&create.body.unwrap()).unwrap(), json!({"base":"main","title":"Bottom layer","body":"","push":false}));

    let above = PrStackCreateRequest { above: Some(42), base: None, title: "Top layer".into(), body: "Why".into(), push: true };
    let create = pr_stack_create(workspace, &above).unwrap();
    assert_eq!(serde_json::from_str::<Value>(&create.body.unwrap()).unwrap(), json!({"above":42,"title":"Top layer","body":"Why","push":true}));

    let delete = pr_stack_delete(workspace, stack);
    assert_eq!((delete.method, delete.path.as_str()), (Method::Delete, "/api/workspaces/proj%2Fone%3F%23/pr-stack/stack%2Fone%3F%23"));
    assert!(delete.body.is_none());

    let merge = pr_stack_merge(workspace, stack, &PrStackMergeRequest { archive: true }).unwrap();
    assert_eq!((merge.method, merge.path.as_str()), (Method::Post, "/api/workspaces/proj%2Fone%3F%23/pr-stack/stack%2Fone%3F%23/merge"));
    assert_eq!(serde_json::from_str::<Value>(&merge.body.unwrap()).unwrap(), json!({"archive":true}));
}
