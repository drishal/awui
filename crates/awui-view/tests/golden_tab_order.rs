//! `src/web/tab-order.ts` against `awui_view::tab_order`.
mod common;
use awui_view::tab_order::{self, TabRect};
use awui_view::tabs::{Tab, TabState};
use common::{arg, check, num};
use serde_json::json;

fn index(args: &[serde_json::Value], i: usize) -> i64 { args.get(i).and_then(serde_json::Value::as_i64).unwrap_or(0) }

#[test]
fn tab_order_answers_as_the_web_does() {
    check("tab-order", |fun, args| {
        Some(match fun {
            "pinnedCount" => json!(tab_order::pinned_count(&arg::<Vec<Tab>>(args, 0))),
            "keepGroups" => json!(tab_order::keep_groups(&arg::<Vec<Tab>>(args, 0))),
            "groupRange" => json!(tab_order::group_range(&arg::<Vec<Tab>>(args, 0), index(args, 1))),
            "moveTab" => json!(tab_order::move_tab(&arg::<TabState>(args, 0), index(args, 1), index(args, 2))),
            "setPinned" => json!(tab_order::set_pinned(&arg::<TabState>(args, 0), index(args, 1), args.get(2).and_then(serde_json::Value::as_bool).unwrap_or(false))),
            "dropSlot" => json!(tab_order::drop_slot(&arg::<Vec<Tab>>(args, 0), &arg::<Vec<TabRect>>(args, 1), index(args, 2), num(args, 3))),
            "clampDrag" => json!(tab_order::clamp_drag(&arg::<Vec<Tab>>(args, 0), &arg::<Vec<TabRect>>(args, 1), index(args, 2), num(args, 3))),
            "slideOf" => json!(tab_order::slide_of(index(args, 0), index(args, 1), index(args, 2))),
            _ => return None,
        })
    });
}
