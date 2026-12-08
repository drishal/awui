//! `src/web/session-groups.ts` against `awui_view::session_groups`.
mod common;
use awui_client::ChatStatus;
use awui_view::session_groups as groups;
use common::{arg, check, num, str};
use serde_json::{Value, json};

#[test]
fn session_groups_answer_as_the_web_does() {
    check("session-groups", |fun, args| {
        Some(match fun {
            "isBusy" => {
                let status = if args[0].is_null() { None } else { Some(arg::<ChatStatus>(args, 0)) };
                json!(groups::is_busy(status.as_ref()))
            }
            "isWorking" => {
                let status = if args[0].is_null() { None } else { Some(arg::<ChatStatus>(args, 0)) };
                json!(groups::is_working(status.as_ref()))
            }
            "recency" => json!(groups::recency(&arg(args, 0))),
            "isTrunkBranch" => json!(groups::is_trunk_branch(args[0].as_str())),
            "placeOf" => json!(groups::place_of(&arg(args, 0), &arg(args, 1))),
            "visibleSessions" => json!(groups::visible_sessions(&arg(args, 0), &arg(args, 1))),
            "groupByProject" => json!(groups::group_by_project(&arg(args, 0), &arg(args, 1))),
            "sidebarSections" => json!(groups::sidebar_sections(&arg(args, 0), &arg(args, 1))),
            "pinnedSessions" => json!(groups::pinned_sessions(&arg(args, 0), &arg(args, 1))),
            "archivedCount" => json!(groups::archived_count(&arg(args, 0), args[1].as_str())),
            "wakeLabel" => json!(groups::wake_label(num(args, 0), num(args, 1), num(args, 2))),
            "snoozeOptions" => json!(groups::snooze_options(num(args, 0), num(args, 1))),
            "snoozeInputDefault" => json!(groups::snooze_input_default(num(args, 0), num(args, 1))),
            "snoozeInputAt" => json!(groups::snooze_input_at(str(args, 0), num(args, 1), num(args, 2))),
            "dateGroup" => json!(groups::date_group(num(args, 0), num(args, 1), num(args, 2) as u32, num(args, 3))),
            "headCutoff" => {
                let times = args[0].as_array().unwrap().iter().map(Value::as_f64).collect::<Option<Vec<_>>>().unwrap();
                let cutoff = groups::head_cutoff(&times, num(args, 1), num(args, 2) as u32, num(args, 3));
                if cutoff.is_finite() { json!(cutoff) } else if cutoff.is_sign_negative() { Value::Null } else { json!("Infinity") }
            }
            "projectRows" => json!(groups::project_rows(&arg::<Vec<groups::ProjectSession>>(args, 0), &arg(args, 1))),
            "movedOrder" => json!(groups::moved_order(&arg::<Vec<groups::ProjectRow>>(args, 0), str(args, 1), &arg(args, 2))),
            "focusProject" => json!(groups::focus_project(&arg(args, 0), str(args, 1), &arg(args, 2))),
            "sessionScope" => json!(groups::session_scope(&arg(args, 0), &arg(args, 1))),
            "plainPreview" => json!(groups::plain_preview(str(args, 0))),
            _ => return None,
        })
    });
}
