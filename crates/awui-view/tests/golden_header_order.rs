//! `src/web/header-order.ts` against `awui_view::header_order`.
mod common;
use awui_view::header_order::{self, HeaderTool, ToolRect};
use common::{arg, check, num};
use serde_json::json;

#[test]
fn header_order_answers_as_the_web_does() {
    check("header-order", |fun, args| {
        Some(match fun {
            "readHeaderOrder" => json!(header_order::read_header_order(&args[0])),
            "moveShown" => json!(header_order::move_shown(&arg::<Vec<HeaderTool>>(args, 0), &arg::<Vec<HeaderTool>>(args, 1), num(args, 2), num(args, 3)).unwrap_or_else(|| arg::<Vec<HeaderTool>>(args, 0))),
            "sameOrder" => json!(header_order::same_order(&arg::<Vec<HeaderTool>>(args, 0), &arg::<Vec<HeaderTool>>(args, 1))),
            "toolSlot" => json!(header_order::tool_slot(&arg::<Vec<ToolRect>>(args, 0), num(args, 1), num(args, 2))),
            "clampToolDrag" => json!(header_order::clamp_tool_drag(&arg::<Vec<ToolRect>>(args, 0), num(args, 1), num(args, 2))),
            "toolShift" => json!(header_order::tool_shift(&arg::<Vec<ToolRect>>(args, 0), num(args, 1), num(args, 2), num(args, 3))),
            _ => return None,
        })
    });
}
