//! `src/web/pane-widths.ts` against `awui_view::pane_widths`.
mod common;
use awui_view::pane_widths::{self, PaneBounds, PaneKey};
use common::{arg, check, num, str};
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[test]
fn pane_widths_answers_as_the_web_does() {
    check("pane-widths", |fun, args| {
        Some(match fun {
            "paneBounds" => json!(pane_widths::pane_bounds(str(args, 0), num(args, 1), num(args, 2))),
            "clampPane" => json!(pane_widths::clamp_pane(num(args, 0), arg(args, 1))),
            "paneKey" => {
                let bounds: PaneBounds = arg(args, 2);
                match pane_widths::pane_key(str(args, 0), num(args, 1), bounds, args[3].as_bool().unwrap()) {
                    PaneKey::Reset => Value::Null,
                    PaneKey::Width(width) => json!(width),
                    PaneKey::Ignored => json!({"ignored":true}),
                }
            }
            "paneStyle" => json!(pane_widths::pane_style(&args[0].as_object().unwrap().iter().filter_map(|(key, value)| value.as_f64().map(|value| (key.clone(), value))).collect::<BTreeMap<_, _>>())),
            "readPaneWidths" => json!(pane_widths::read_pane_widths(&args[0])),
            _ => return None,
        })
    });
}
