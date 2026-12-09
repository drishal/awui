//! `src/atui/sidebar-nav.ts` against `awui_view::sidebar_nav`.
mod common;
use awui_view::session_groups::SessionsOverview;
use awui_view::sidebar_nav::*;
use common::{arg, check};
use serde_json::{Value, json};

fn folds(args: &[Value], at: usize) -> std::collections::HashSet<String> { arg::<Vec<String>>(args, at).into_iter().collect() }

#[test]
fn sidebar_nav_answers_as_atui_does() {
    check("sidebar-nav", |fun, args| {
        Some(match fun {
            "sidebarRows" => json!(sidebar_rows(&arg(args, 0), &arg(args, 1), &folds(args, 2))),
            "sidebarProjects" => json!(sidebar_projects(&arg::<SessionsOverview>(args, 0), &arg(args, 1))),
            "projectOpen" => json!(project_open(&folds(args, 0), common::str(args, 1), arg(args, 2))),
            "nestDelegated" => json!(nest_delegated(&arg::<Vec<_>>(args, 0))),
            "sidebarSelectedIndex" => json!(sidebar_selected_index(&arg::<Vec<_>>(args, 0), args.get(1).and_then(Value::as_str))),
            "sidebarFolded" => json!(sidebar_folded(&folds(args, 0), &arg(args, 1), args.get(2).and_then(Value::as_str)).into_iter().collect::<Vec<_>>()),
            "sidebarKey" => { let index = common::num(args, 0) as usize; let rows = source_rows(); json!(sidebar_key(rows.get(index), index, &rows)) },
            "sidebarParentKey" => { let rows = source_rows(); json!(sidebar_parent_key(&rows, rows.get(common::num(args, 0) as usize))) },
            "sidebarTabRow" => { let rows = source_rows(); json!(sidebar_tab_row(&rows, common::num(args, 0) as usize)) },
            "indexed" => {
                let rows: Vec<SidebarRow> = arg(args, 0);
                let index = common::num(args, 1) as usize;
                json!([json!(sidebar_key(rows.get(index), index, &rows)), json!(sidebar_parent_key(&rows, rows.get(index))), json!(sidebar_tab_row(&rows, index))])
            }
            "folded" => {
                let rows = source_rows();
                let row = rows.iter().find(|row| matches!(row, SidebarRow::Project { workspace, .. } if workspace.id == "notes")).unwrap();
                json!(sidebar_folded(&Default::default(), row, Some("tree")).into_iter().collect::<Vec<_>>())
            }
            _ => return None,
        })
    });
}

/// The TS golden's baseline rows are also fed back to its row-key cases.
fn source_rows() -> Vec<SidebarRow> {
    let json = include_str!("../../../tests/fixtures/view/sidebar-nav.json");
    let value: Value = serde_json::from_str(json).unwrap();
    let args = value["cases"].as_array().unwrap().iter().find(|case| case["fn"] == "sidebarRows").unwrap()["args"].clone();
    sidebar_rows(&serde_json::from_value(args[0].clone()).unwrap(), &serde_json::from_value(args[1].clone()).unwrap(), &Default::default())
}
