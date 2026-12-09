//! The pure half of `src/web/themes.ts` against `awui_view::themes`.
mod common;
use awui_view::themes as themes;
use common::{arg, check, str};
use serde_json::{json, Value};

#[test]
fn themes_answer_as_the_web_does() {
    check("themes", |fun, args| Some(match fun {
        "schemeKey" => json!(themes::scheme_key(args.first().and_then(Value::as_str))),
        "themeOptions" => {
            let list = arg::<Option<Value>>(args, 0);
            let entries = list.as_ref().map(|list| arg::<Vec<themes::ThemeEntry>>(&[list["themes"].clone()], 0)).unwrap_or_default();
            json!(themes::theme_options(list.as_ref().map(|_| entries.as_slice())))
        }
        "currentThemeKey" => json!(themes::current_theme_key(args.first().filter(|ui| !ui.is_null()).map(|_| arg::<themes::ThemeSelection>(args, 0)).as_ref(), arg(args, 1))),
        "entryInfo" => json!(themes::entry_info(&arg(args, 0))),
        "optionLook" => json!(themes::option_look(&arg(args, 0))),
        "chipKeys" => json!(themes::CHIP_KEYS),
        "themeFileName" => {
            let entry = args.first().unwrap();
            json!(themes::theme_file_name(entry["id"].as_str(), str(&[entry["name"].clone()], 0)))
        }
        _ => return None,
    }));
}
