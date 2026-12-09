//! `src/web/app-update.ts` against `awui_view::app_update`.
mod common;
use awui_view::app_update::{self, BuildNotice};
use common::{arg, check};
use serde_json::json;

#[test]
fn app_update_answers_as_the_web_does() {
    check("app-update", |fun, args| {
        Some(match fun {
            "rememberBuild" => {
                let mut notice = BuildNotice::default();
                for build in arg::<Vec<Option<String>>>(args, 0) { app_update::remember_build(&mut notice, build.as_deref()); }
                json!(notice.stale)
            }
            "checkForNewBuild" => {
                let mut notice = BuildNotice::default();
                app_update::remember_build(&mut notice, args[0].as_str());
                let answer = args.get(1).unwrap();
                let status = if answer == "offline" { 0 } else { answer["status"].as_u64().unwrap_or(0) };
                let healthy = (200..300).contains(&status).then(|| json!({"build":answer["build"]}));
                json!(app_update::check_for_new_build(&mut notice, healthy.as_ref()))
            }
            "repeatedCheck" => {
                let mut notice = BuildNotice::default();
                app_update::remember_build(&mut notice, args[0].as_str());
                let mut calls = 0;
                for build in arg::<Vec<String>>(args, 1) {
                    if notice.stale || notice.loaded.is_empty() { continue; }
                    calls += 1;
                    app_update::check_for_new_build(&mut notice, Some(&json!({"build":build})));
                }
                json!({"stale":notice.stale,"calls":calls})
            }
            "constants" => json!({"pollMs":app_update::POLL_MS,"takeoverMs":app_update::TAKEOVER_MS}),
            _ => return None,
        })
    });
}
