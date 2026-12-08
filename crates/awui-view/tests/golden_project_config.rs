//! `src/web/project-config.ts` against `awui_view::project_config`.
mod common;
use awui_view::project_config::{self, ProjectConfigStatus};
use common::{arg, check};
use serde_json::{Value, json};

fn status(args: &[Value]) -> Option<ProjectConfigStatus> { arg(args, 0) }

#[test]
fn project_config_answers_as_the_web_does() {
    check("project-config", |fun, args| {
        Some(match fun {
            "projectConfigWants" => json!(project_config::project_config_wants(&arg(args, 0))),
            "canRunSetup" => json!(project_config::can_run_setup(status(args).as_ref())),
            "trustLabel" => json!(project_config::trust_label(&arg(args, 0))),
            "defaultBase" => json!(project_config::default_base(status(args).as_ref())),
            _ => return None,
        })
    });
}
