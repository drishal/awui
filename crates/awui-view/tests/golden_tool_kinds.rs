//! `src/web/tool-kinds.ts` against `awui_view::tool_kinds`.
mod common;
use awui_view::tool_kinds::{icon_stack, monogram, row_mark, script_call_chips, script_lead_chip, server_hue, tool_kind, tool_kinds, used_label, ToolKindChip};
use awui_view::turns::{ChatItem, ToolItem};
use common::{arg, check, str};
use common::num;
use serde_json::json;

#[test]
fn tool_kinds_answers_as_the_web_does() {
    check("tool-kinds", |fun, args| {
        Some(match fun {
            "toolKind" => json!(tool_kind(&arg::<ToolItem>(args, 0))),
            "rowMark" => json!(row_mark(&arg::<ToolKindChip>(args, 0))),
            "scriptCallChips" => json!(script_call_chips(&arg::<ToolItem>(args, 0))),
            "scriptLeadChip" => json!(script_lead_chip(&arg::<ToolItem>(args, 0))),
            "toolKinds" => json!(tool_kinds(&arg::<Vec<ChatItem>>(args, 0))),
            "iconStack" => {
                let kinds = arg::<Vec<ToolKindChip>>(args, 0);
                let max = num(args, 1);
                json!(icon_stack(&kinds, if max.is_nan() || max < 0.0 { 0 } else { max as usize }))
            }
            "monogram" => json!(monogram(str(args, 0))),
            "serverHue" => json!(server_hue(str(args, 0))),
            "usedLabel" => json!(used_label(num(args, 0).max(0.0) as usize)),
            _ => return None,
        })
    });
}
