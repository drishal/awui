//! `src/web/unified-navigation.ts` against `awui_view::unified_navigation`.
mod common;
use awui_view::unified_navigation;
use common::{arg, check, num, str};
use serde_json::{Value, json};
use std::collections::HashMap;

#[test]
fn unified_navigation_answers_as_the_web_does() {
    check("unified-navigation", |fun, args| {
        Some(match fun {
            "stableOrder" => json!(unified_navigation::stable_order(&arg::<Vec<String>>(args, 0), &arg::<Vec<String>>(args, 1), args[2].as_bool().unwrap())),
            "inboxSections" => json!(unified_navigation::inbox_sections_with(&arg::<Vec<awui_view::session_groups::ProjectSession>>(args, 0), num(args, 1), |_session| args.get(2).and_then(Value::as_bool).unwrap_or(_session.status == Some(awui_client::ChatStatus::Running)))),
            "inboxPlaces" => json!(unified_navigation::inbox_places(&arg(args, 0))),
            "heldPlaces" => json!(unified_navigation::held_places(&arg::<Vec<(String, String)>>(args, 0), &arg::<Vec<unified_navigation::InboxRowPlace>>(args, 1), args[2].as_bool().unwrap())),
            "inboxByProject" => json!(unified_navigation::inbox_by_project(&arg::<Vec<awui_view::session_groups::ProjectSession>>(args, 0))),
            "matchesBrowserFilters" => json!(unified_navigation::matches_browser_filters_at(&arg(args, 0), &arg(args, 1), num(args, 2), num(args, 3))),
            "browserSessions" => json!(unified_navigation::browser_sessions_at(&arg(args, 0), &arg(args, 1), str(args, 2), &arg::<Vec<(String, String)>>(args, 3).into_iter().collect::<HashMap<_, _>>(), num(args, 4), num(args, 5))),
            "opensNewTab" => json!(unified_navigation::opens_new_tab(args[0]["ctrlKey"].as_bool().unwrap_or(false), args[0]["metaKey"].as_bool().unwrap_or(false), false)),
            "constants" => json!({"emptyFilters": unified_navigation::empty_browser_filters()}),
            _ => return None,
        })
    });
}
