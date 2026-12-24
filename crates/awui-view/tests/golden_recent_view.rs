//! `src/web/recent-view.ts` against `awui_view::recent_view`.
mod common;
use awui_view::recent_view;
use common::{arg, check};
use serde_json::json;

#[test]
fn recent_view_answers_as_the_web_does() {
    check("recent-view", |fun, args| {
        Some(match fun {
            "projectTag" => json!(recent_view::project_tag(&arg(args, 0), &arg(args, 1))),
            "recentRows" => json!(recent_view::recent_rows(&arg(args, 0), &arg(args, 1), args.get(2).and_then(|v| v.as_u64()).map_or(recent_view::RECENT_PAGE, |x| x as usize), &arg::<Option<Vec<String>>>(args, 3).unwrap_or_default())),
            "pageThatFits" => json!(recent_view::page_that_fits(&arg::<Vec<_>>(args, 0), arg(args, 1), arg(args, 2))),
            "recentPage" => json!(recent_view::RECENT_PAGE),
            "showMore" => json!(recent_view::SHOW_MORE),
            _ => return None,
        })
    });
}
