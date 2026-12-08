//! `src/web/palette.ts` against `awui_view::palette`.
mod common;
use awui_view::palette::{self, PaletteItem};
use common::{arg, check, num, str};
use serde_json::{Value, json};

#[test]
fn palette_answers_as_the_web_does() {
    check("palette", |fun, args| {
        Some(match fun {
            "rankItems" => json!(palette::rank_items(&arg::<Vec<PaletteItem>>(args, 0), str(args, 1), num(args, 2) as usize)),
            "isPaletteKey" => {
                let event: Value = args[0].clone();
                json!(palette::is_palette_key(event["key"].as_str().unwrap(), event["ctrlKey"].as_bool().unwrap(), event["metaKey"].as_bool().unwrap(), event["altKey"].as_bool().unwrap(), event["shiftKey"].as_bool().unwrap(), args[1].as_bool().unwrap()))
            }
            _ => return None,
        })
    });
}
