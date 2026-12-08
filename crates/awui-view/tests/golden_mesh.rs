//! `src/web/mesh.ts` against `awui_view::mesh`.
mod common;
use awui_view::mesh::{self, MeshApproval, MeshHostTerminal};
use common::{arg, check, num, str};
use serde_json::json;
#[test]
fn mesh_answers_as_the_web_does() {
    check("mesh", |fun, args| {
        Some(match fun {
            "sasLabel" => json!(mesh::sas_label(str(args, 0))),
            "transportLabel" => json!(mesh::transport_label(str(args, 0))),
            "sourceLabel" => json!(mesh::source_label(str(args, 0))),
            "timeLeft" => json!(mesh::time_left(num(args, 0), num(args, 1))),
            "taskStateLabel" => json!(mesh::task_state_label(str(args, 0))),
            "approvalLine" => json!(mesh::approval_line(&arg::<MeshApproval>(args, 0), num(args, 1))),
            "hostTermLine" => json!(mesh::host_term_line(&arg::<MeshHostTerminal>(args, 0))),
            _ => return None,
        })
    });
}
