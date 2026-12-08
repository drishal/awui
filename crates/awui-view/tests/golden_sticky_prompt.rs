//! `src/web/sticky-prompt.ts` against `awui_view::sticky_prompt`.
mod common;
use awui_view::sticky_prompt::{self, TurnBox};
use common::{arg, check, num, str};
use serde_json::json;

#[test]
fn sticky_prompt_answers_as_the_web_does() {
    check("sticky-prompt", |fun, args| {
        Some(match fun {
            "stickyTurn" => {
                let boxes = arg::<Vec<Option<TurnBox>>>(args, 1);
                let start = args.get(3).and_then(|value| value.as_u64()).unwrap_or(0) as usize;
                json!(sticky_prompt::sticky_turn_with(args[0].as_u64().unwrap() as usize, |index| if index < start { None } else { boxes.get(index - start).cloned().flatten() }, num(args, 2)))
            }
            "stickyLine" => json!(sticky_prompt::sticky_line(str(args, 0))),
            "stickyLabel" => json!(sticky_prompt::sticky_label(num(args, 0), str(args, 1))),
            "constants" => json!({"barPx": sticky_prompt::STICKY_BAR_PX}),
            _ => return None,
        })
    });
}
