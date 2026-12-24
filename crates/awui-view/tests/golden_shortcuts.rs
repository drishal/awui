//! `src/web/shortcuts.ts` against `awui_view::shortcuts`.
mod common;
use awui_view::shortcuts;
use common::{arg, check, str};
use serde_json::{Value, json};

fn boolean(args: &[Value], field: &str) -> bool { args[0][field].as_bool().unwrap_or(false) }
fn mac(args: &[Value], index: usize) -> bool { args.get(index).and_then(Value::as_bool).unwrap_or(false) }

#[test]
fn shortcuts_answer_as_the_web_does() {
    check("shortcuts", |fun, args| {
        Some(match fun {
            "shortcuts" => json!(shortcuts::shortcuts()),
            "onMacString" => json!(shortcuts::on_mac(str(args, 0))),
            "isModKey" => json!(shortcuts::is_mod_key(boolean(args, "ctrlKey"), boolean(args, "metaKey"), mac(args, 1))),
            "keyCaps" => json!(shortcuts::key_caps(str(args, 0), mac(args, 1))),
            "keyHint" => json!(shortcuts::key_hint(str(args, 0), mac(args, 1))),
            "shortcutHint" => json!(shortcuts::shortcut_hint(str(args, 0), mac(args, 1))),
            "filterShortcuts" => json!(shortcuts::filter_shortcuts(str(args, 0), mac(args, 1))),
            "balanceColumns" => json!(shortcuts::balance_columns(&arg::<Vec<shortcuts::ShortcutGroupView>>(args, 0))),
            "isShortcutsKey" => json!(shortcuts::is_shortcuts_key(args[0]["key"].as_str().unwrap_or(""), boolean(args, "ctrlKey"), boolean(args, "metaKey"), boolean(args, "altKey"), args[0]["target"]["included"].as_bool().unwrap_or(false), mac(args, 1))),
            "isNewChatKey" => json!(shortcuts::is_new_chat_key(args[0]["code"].as_str().unwrap_or(""), boolean(args, "ctrlKey"), boolean(args, "metaKey"), boolean(args, "altKey"), boolean(args, "shiftKey"), args[0]["target"]["inBox"].as_bool().unwrap_or(false), mac(args, 1))),
            "tabStep" => json!(shortcuts::tab_step(args[0]["code"].as_str().unwrap_or(""), boolean(args, "ctrlKey"), boolean(args, "metaKey"), boolean(args, "altKey"), boolean(args, "shiftKey"), mac(args, 1))),
            "isDictateKey" => json!(shortcuts::is_dictate_key(args[0]["code"].as_str().unwrap_or(""), boolean(args, "ctrlKey"), boolean(args, "metaKey"), boolean(args, "altKey"), boolean(args, "shiftKey"), mac(args, 1))),
            _ => return None,
        })
    });
}
