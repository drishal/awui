//! The `src/web/selection-mode.ts` state machine against `awui_view::selection_mode`.
mod common;
use awui_view::selection_mode::{self, SelectionMode};
use common::{arg, check};
use serde::Deserialize;
use serde_json::json;

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum Action { Enter { id: Option<String> }, Leave, Toggle { id: String, shift: bool } }

#[test]
fn selection_mode_answers_as_the_web_does() {
    check("selection-mode", |fun, args| {
        Some(match fun {
            "selectionMode" => {
                let order: Vec<String> = arg(args, 0);
                let actions: Vec<Action> = serde_json::from_value(args[1].clone()).unwrap();
                let mut state = SelectionMode::default();
                for action in actions {
                    match action {
                        Action::Enter { id } => state = selection_mode::enter_selection(id.as_deref()),
                        Action::Leave => state = selection_mode::leave_selection(),
                        Action::Toggle { id, shift } => state = selection_mode::toggle_selection(&state, &order, &id, shift),
                    }
                }
                json!(state)
            }
            _ => return None,
        })
    });
}
