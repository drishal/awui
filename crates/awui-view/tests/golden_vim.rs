//! `src/atui/vim.ts` against `awui_view::vim`.
mod common;
use awui_view::vim;
use common::{check, num, str};
use serde_json::json;

#[test]
fn vim_answers_as_atui_does() {
    check("vim", |fun, args| {
        Some(match fun {
            "vimKey" => {
                let key: vim::VimKey = serde_json::from_value(args[0].clone()).expect("key");
                json!(vim::vim_key(&key, str(args, 1)))
            }
            "turnOffset" => json!(vim::turn_offset(&args[0].as_array().expect("tops").iter().map(|top| top.as_i64().expect("row")).collect::<Vec<_>>(), num(args, 1) as i64, num(args, 2) as i64)),
            "pushJump" => {
                let list: Vec<vim::Jump> = args[0].as_array().expect("jumps").iter().map(|jump| vim::Jump { y: jump["y"].as_i64().expect("y") }).collect();
                json!(vim::push_jump(&list, num(args, 1) as i64, num(args, 2) as i64))
            }
            _ => return None,
        })
    });
}
