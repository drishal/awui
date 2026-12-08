//! `src/web/toast-stack.ts` against `awui_view::toast_stack`.
mod common;
use awui_view::toast_stack::{self, Toast, ToastInput};
use common::{arg, check, num, str};
use serde_json::json;

#[test]
fn toast_stack_answers_as_the_web_does() {
    check("toast-stack", |fun, args| {
        Some(match fun {
            "pushToast" => {
                let stack = arg::<Vec<Toast>>(args, 0);
                // Golden stacks retain the ids allocated in the same sequence; a caller supplies its own lasting counter.
                let mut counter = args.get(4).and_then(serde_json::Value::as_u64).map_or_else(|| stack.iter().filter_map(|toast| toast.id.strip_prefix("toast-")?.parse::<u64>().ok()).max().unwrap_or(0), |next| next - 1);
                json!({
                "stack": toast_stack::push_toast(&stack, &arg::<ToastInput>(args, 1), num(args, 2), args.get(3).and_then(serde_json::Value::as_bool).unwrap_or(false), &mut counter),
                "counter": counter,
            })
            }
            "dismissToast" => json!(toast_stack::dismiss_toast(&arg::<Vec<Toast>>(args, 0), str(args, 1), num(args, 2))),
            "holdToasts" => json!(toast_stack::hold_toasts(&arg::<Vec<Toast>>(args, 0), num(args, 1))),
            "releaseToasts" => json!(toast_stack::release_toasts(&arg::<Vec<Toast>>(args, 0), num(args, 1))),
            "sweepToasts" => json!(toast_stack::sweep_toasts(&arg::<Vec<Toast>>(args, 0), num(args, 1))),
            "nextDeadline" => json!(toast_stack::next_deadline(&arg::<Vec<Toast>>(args, 0))),
            "layoutToasts" => json!(toast_stack::layout_toasts(&arg::<Vec<Toast>>(args, 0))),
            "stackOffset" => json!(toast_stack::stack_offset(num(args, 0), num(args, 1), num(args, 2))),
            "stackInset" => json!(toast_stack::stack_inset(num(args, 0))),
            _ => return None,
        })
    });
}
