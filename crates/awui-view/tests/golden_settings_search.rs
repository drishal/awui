//! `src/web/settings-search.ts` against `awui_view::settings_search`.
mod common;
use awui_view::settings_search as s;
use common::{arg, check, str};
use serde_json::json;

#[test]
fn settings_search_answers_as_the_web_does() {
    check("settings-search", |fun, args| match fun {
        "matchSettings" => Some(json!(s::match_settings(&arg::<Vec<s::SettingsSectionText>>(args, 0), str(args, 1)))),
        _ => None,
    });
}
