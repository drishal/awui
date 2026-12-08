//! `src/web/project-path.ts` against `awui_view::project_path`.
mod common;
use awui_view::project_path;
use common::{check, num, str};
use serde_json::{json, Value};

#[test]
fn project_path_answers_as_the_web_does() {
    check("project-path", |fun, args| {
        Some(match fun {
            "homePath" => json!(project_path::home_path(str(args, 0), str(args, 1))),
            "middlePath" => json!(project_path::middle_path(str(args, 0), num(args, 1))),
            "shortPath" => json!(project_path::short_path(str(args, 0), str(args, 1), if args.len() > 2 { num(args, 2) } else { project_path::SHORT_PATH_MAX })),
            _ => return None,
        })
    });
}
