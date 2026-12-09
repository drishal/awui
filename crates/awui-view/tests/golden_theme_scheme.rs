//! `src/shared/theme-scheme.ts` against `awui_view::theme_scheme`.
mod common;
use awui_view::theme_scheme;
use common::{arg, check, str};
use serde_json::json;

#[test]
fn theme_scheme_answers_as_the_web_does() {
    check("theme-scheme", |fun, args| Some(match fun {
        "schemeKeys" => json!({"base16": theme_scheme::BASE16_KEYS, "base24": theme_scheme::BASE24_KEYS}),
        "cleanSchemeName" => json!(theme_scheme::clean_scheme_name(str(args, 0))),
        "luminance" => json!(theme_scheme::luminance(str(args, 0))),
        "contrast" => json!(theme_scheme::contrast(str(args, 0), str(args, 1))),
        "polarityOf" => json!(theme_scheme::polarity_of(str(args, 0))),
        "isHexColor" => json!(theme_scheme::is_hex_color(str(args, 0))),
        "isFontName" => json!(theme_scheme::is_font_name(str(args, 0))),
        "buildThemeVars" => json!(theme_scheme::build_theme_vars(&arg(args, 0))),
        "schemeToYaml" => json!(theme_scheme::scheme_to_yaml(&arg(args, 0))),
        _ => return None,
    }));
}
