//! `src/web/file-drop.ts` against `awui_view::file_drop`.
mod common;
use awui_view::file_drop as f;
use common::{arg, check, num, str};
use serde_json::json;

#[test]
fn file_drop_answers_as_the_web_does() {
    check("file-drop", |fun, args| Some(match fun {
        "matchProjectFile" => json!(f::match_project_file(str(args, 0), &arg::<Vec<String>>(args, 1))),
        "uploadProblem" => json!(f::upload_problem(&arg(args, 0))),
        "addQuestion" => json!(f::add_question(&arg::<Vec<String>>(args, 0))),
        "dropHint" => json!(f::drop_hint(&arg::<Vec<f::FileDescriptor>>(args, 0))),
        "hasOtherFiles" => json!(f::has_other_files(&arg::<Vec<f::FileDescriptor>>(args, 0))),
        "otherFiles" => json!(f::other_files(arg::<Option<Vec<f::FileDescriptor>>>(args, 0).as_deref())),
        "insertReference" => json!(f::insert_reference(str(args, 0), num(args, 1) as usize, num(args, 2) as usize, str(args, 3))),
        _ => return None,
    }));
}
