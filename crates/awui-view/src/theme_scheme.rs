//! A base16 / base24 scheme as data, and the CSS custom properties it becomes (`src/shared/theme-scheme.ts`).
//! Shared so the theme editor previews exactly what the server serves: the same roles, contrast checks and nudges.
//! Pure (no YAML parser, no filesystem); a host parses files into a `Scheme` or builds one from colour pickers.

use crate::strings::{trim_js, utf16_slice};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// base00…base0F, in order: every scheme has them.
pub const BASE16_KEYS: [&str; 16] = ["base00", "base01", "base02", "base03", "base04", "base05", "base06", "base07", "base08", "base09", "base0A", "base0B", "base0C", "base0D", "base0E", "base0F"];
/// base10…base17: base24's extra brights, optional.
pub const BASE24_KEYS: [&str; 8] = ["base10", "base11", "base12", "base13", "base14", "base15", "base16", "base17"];

/// The light or dark page the scheme is intended for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Polarity { Dark, Light }
/// Optional font family choices; an absent and an empty choice mean the same thing.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SchemeFonts {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sans: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mono: Option<String>,
}
/// Lower-case `#rrggbb` colours keyed base00…base0F, and base10…base17 for base24.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Scheme {
    pub name: String,
    pub polarity: Polarity,
    pub palette: Map<String, Value>,
    pub fonts: SchemeFonts,
}

/// A scheme name made safe to show and write back: Unicode letters/numbers and a few marks, at most 60 UTF-16 units.
pub fn clean_scheme_name(raw: &str) -> String {
    let cleaned: String = raw.chars().filter(|c| c.is_alphabetic() || c.is_numeric() || matches!(c, ' ' | '.' | '_' | '(' | ')' | '-')).collect();
    utf16_slice(trim_js(&cleaned), 0, 60)
}

/// Exact six-digit hex, with or without `#`. Other strings never become CSS variables.
pub fn is_hex_color(text: &str) -> bool {
    let digits = text.strip_prefix('#').unwrap_or(text);
    digits.len() == 6 && digits.bytes().all(|b| b.is_ascii_hexdigit())
}
/// A font family name that cannot escape a CSS font stack.
pub fn is_font_name(text: &str) -> bool {
    (1..=64).contains(&text.encode_utf16().count()) && text.bytes().all(|b| b.is_ascii_alphanumeric() || b == b' ' || b == b'-')
}

fn to_rgb(hex: &str) -> [f64; 3] {
    let n = u32::from_str_radix(&hex[1..], 16).unwrap_or(0);
    [((n >> 16) & 255) as f64, ((n >> 8) & 255) as f64, (n & 255) as f64]
}
/// JavaScript's Math.round on a nonnegative channel: an exact half rounds up; other fractions use the nearer integer.
fn round_js(value: f64) -> u8 {
    let floor = value.floor();
    let rounded = if value == floor + 0.5 { floor + 1.0 } else { value.round() };
    rounded.clamp(0.0, 255.0) as u8
}
fn to_hex(rgb: [f64; 3]) -> String { format!("#{:02x}{:02x}{:02x}", round_js(rgb[0]), round_js(rgb[1]), round_js(rgb[2])) }

/// WCAG relative luminance of a six-digit CSS colour.
pub fn luminance(hex: &str) -> f64 {
    let [r, g, b] = to_rgb(hex);
    let linear = |channel: f64| { let s = channel / 255.0; if s <= 0.03928 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) } };
    0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
}
/// WCAG contrast ratio between two six-digit CSS colours.
pub fn contrast(a: &str, b: &str) -> f64 {
    let (hi, lo) = if luminance(a) >= luminance(b) { (luminance(a), luminance(b)) } else { (luminance(b), luminance(a)) };
    (hi + 0.05) / (lo + 0.05)
}
fn mix(a: &str, b: &str, t: f64) -> String {
    let (ca, cb) = (to_rgb(a), to_rgb(b));
    to_hex([ca[0] + (cb[0] - ca[0]) * t, ca[1] + (cb[1] - ca[1]) * t, ca[2] + (cb[2] - ca[2]) * t])
}
fn ensure(fg: &str, backgrounds: &[&str], min: f64, toward_light: bool) -> (String, bool) {
    let ok = |colour: &str| backgrounds.iter().all(|bg| contrast(colour, bg) >= min);
    if ok(fg) { return (fg.into(), false); }
    let target = if toward_light { "#ffffff" } else { "#000000" };
    let mut t = 0.0;
    while t <= 1.0001 {
        t += 0.05;
        let candidate = mix(fg, target, t);
        if ok(&candidate) { return (candidate, true); }
    }
    (target.into(), true)
}
/// The scheme's polarity when the file does not say: dark when its background is.
pub fn polarity_of(base00: &str) -> Polarity { if luminance(base00) < 0.5 { Polarity::Dark } else { Polarity::Light } }

/// The custom properties and the names of roles nudged to a readable contrast.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ThemeVars { pub vars: Map<String, Value>, pub adjusted: Vec<String> }

/// The scheme as the web UI's custom properties. Text roles reach WCAG AA 4.5:1 and controls 3:1
/// on the page, cards and chip surface; a role that falls short moves toward white or black.
pub fn build_theme_vars(scheme: &Scheme) -> ThemeVars {
    let p = &scheme.palette;
    let colour = |key: &str| p.get(key).and_then(Value::as_str).unwrap_or("");
    let light = scheme.polarity == Polarity::Dark;
    let bg = colour("base00");
    let surface = colour("base01");
    let surface2 = colour("base02");
    let mut adjusted = Vec::new();
    let mut role = |name: &str, colour: &str, min: f64, against: &[&str]| {
        let (value, changed) = ensure(colour, against, min, light);
        if changed { adjusted.push(name.into()); }
        value
    };
    let accent = role("accent", colour("base0D"), 3.0, &[bg, surface]);
    let candidates = [bg, colour("base07"), "#000000", "#ffffff"];
    let accent_fg = candidates.into_iter().skip(1).fold(bg, |best, candidate| if contrast(candidate, &accent) > contrast(best, &accent) { candidate } else { best });
    let bright = |key: &str, fallback: &str| p.get(key).and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| mix(fallback, colour("base05"), 0.18));
    let text2 = role("text-2", colour("base04"), 5.0, &[bg, surface, surface2]);
    let muted = mix(&text2, bg, 0.18);
    let muted_text = role("muted-text", &muted, 4.5, &[bg, surface, surface2]);
    let mut vars = Map::new();
    let mut put = |name: &str, value: String| { vars.insert(name.into(), Value::String(value)); };
    put("--bg", bg.into());
    put("--surface", surface.into());
    put("--surface-2", surface2.into());
    put("--selection", surface2.into());
    put("--border", surface2.into());
    put("--control-border", role("control-border", colour("base03"), 3.0, &[bg]));
    put("--text", role("text", colour("base05"), 4.5, &[bg, surface, surface2]));
    put("--text-2", text2);
    put("--muted-text", muted_text);
    put("--muted", role("muted", colour("base03"), 3.0, &[bg, surface]));
    put("--inverse-bg", colour("base07").into());
    put("--inverse-fg", bg.into());
    put("--danger", role("danger", colour("base08"), 4.5, &[bg, surface]));
    put("--orange", role("orange", colour("base09"), 4.5, &[bg, surface]));
    put("--warn", role("warn", colour("base0A"), 4.5, &[bg, surface]));
    put("--ok", role("ok", colour("base0B"), 4.5, &[bg, surface]));
    put("--info", role("info", colour("base0C"), 4.5, &[bg, surface]));
    put("--accent", accent.clone());
    put("--accent-fg", accent_fg.into());
    put("--accent-hover", bright("base16", &accent));
    put("--link", role("link", colour("base0D"), 4.5, &[bg, surface]));
    put("--thinking", role("thinking", colour("base0E"), 3.0, &[bg, surface]));
    // Gold, as in the built-in themes; base0F is a dark orange in most schemes.
    put("--rare", role("rare", colour("base0A"), 4.5, &[bg, surface]));
    // base0F is a harness hue, neither a status nor a look.
    put("--brown", role("brown", colour("base0F"), 4.5, &[bg, surface]));
    put("--danger-hover", bright("base12", colour("base08")));
    put("--ok-hover", bright("base14", colour("base0B")));
    ThemeVars { vars, adjusted }
}

/// The scheme as a tinted-theming YAML file. Every value is a safe literal and double-quoted so YAML
/// never reads `001122` as a number. The caller writes the text; this module performs no filesystem work.
pub fn scheme_to_yaml(scheme: &Scheme) -> String {
    let palette = &scheme.palette;
    let keys: Vec<&str> = BASE16_KEYS.into_iter().chain(BASE24_KEYS).filter(|key| palette.get(*key).and_then(Value::as_str).is_some_and(|value| !value.is_empty())).collect();
    let system = if keys.iter().any(|key| BASE24_KEYS.contains(key)) { "base24" } else { "base16" };
    let clean = clean_scheme_name(&scheme.name);
    let mut lines = vec![format!("system: \"{system}\""), format!("name: \"{}\"", if clean.is_empty() { "Custom" } else { &clean }), format!("variant: \"{}\"", if scheme.polarity == Polarity::Dark { "dark" } else { "light" }), "palette:".into()];
    for key in keys { lines.push(format!("  {key}: \"{}\"", palette.get(key).unwrap().as_str().unwrap().to_lowercase())); }
    let fonts: Vec<(&str, &str)> = [("sans", scheme.fonts.sans.as_deref()), ("mono", scheme.fonts.mono.as_deref())].into_iter().filter_map(|(key, value)| value.filter(|value| is_font_name(value)).map(|value| (key, value))).collect();
    if !fonts.is_empty() {
        lines.push("fonts:".into());
        for (key, value) in fonts { lines.push(format!("  {key}: \"{value}\"")); }
    }
    format!("{}\n", lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn palette(values: &[(&str, &str)]) -> Map<String, Value> { values.iter().map(|(key, value)| (key.to_string(), json!(value))).collect() }
    fn base(polarity: Polarity, values: &[(&str, &str)]) -> Scheme {
        Scheme { name: "Test".into(), polarity, palette: palette(values), fonts: SchemeFonts::default() }
    }
    fn ocean() -> Scheme {
        base(Polarity::Dark, &[("base00", "#001122"), ("base01", "#112233"), ("base02", "#223344"), ("base03", "#556677"), ("base04", "#8899aa"), ("base05", "#c0c5ce"), ("base06", "#dfe1e8"), ("base07", "#eff1f5"), ("base08", "#bf616a"), ("base09", "#d08770"), ("base0A", "#ebcb8b"), ("base0B", "#a3be8c"), ("base0C", "#96b5b4"), ("base0D", "#8fa1b3"), ("base0E", "#b48ead"), ("base0F", "#ab7967")])
    }

    #[test]
    fn meets_contrast_targets_on_page_cards_and_chips() {
        let themes = [ocean(), base(Polarity::Light, &[("base00", "#fafafa"), ("base01", "#f0f0f0"), ("base02", "#e0e0e0"), ("base03", "#a0a1a7"), ("base04", "#696c77"), ("base05", "#383a42"), ("base06", "#202227"), ("base07", "#090a0b"), ("base08", "#e45649"), ("base09", "#986801"), ("base0A", "#c18401"), ("base0B", "#50a14f"), ("base0C", "#0184bc"), ("base0D", "#4078f2"), ("base0E", "#a626a4"), ("base0F", "#986801")])];
        for scheme in themes {
            let result = build_theme_vars(&scheme);
            let value = |name| result.vars[name].as_str().unwrap();
            for role in ["--text", "--text-2", "--muted-text", "--link", "--danger", "--warn", "--ok", "--info"] {
                assert!(contrast(value(role), value("--bg")) >= 4.5, "{role}");
                assert!(contrast(value(role), value("--surface")) >= 4.5, "{role}");
            }
            for role in ["--text-2", "--muted-text"] { assert!(contrast(value(role), value("--surface-2")) >= 4.5, "{role}"); }
            assert!(contrast(value("--text"), value("--surface-2")) > contrast(value("--text-2"), value("--surface-2")));
            assert!(contrast(value("--text-2"), value("--surface-2")) >= contrast(value("--muted-text"), value("--surface-2")));
            for role in ["--accent", "--muted", "--thinking"] { assert!(contrast(value(role), value("--bg")) >= 3.0); }
            assert!(contrast(value("--accent-fg"), value("--accent")) >= 3.0);
            for value in result.vars.values() { assert!(is_hex_color(value.as_str().unwrap())); }
        }
    }

    #[test]
    fn raises_an_unreadable_role_instead_of_shipping_it() {
        let mut scheme = ocean();
        scheme.palette.insert("base05".into(), json!("#1a2a3a"));
        let result = build_theme_vars(&scheme);
        assert!(result.adjusted.contains(&"text".into()));
        assert!(contrast(result.vars["--text"].as_str().unwrap(), "#001122") >= 4.5);
    }

    #[test]
    fn uses_base24_brights_for_hover_states() {
        let mut scheme = ocean();
        scheme.palette.insert("base16".into(), json!("#5588ff"));
        assert_eq!(build_theme_vars(&scheme).vars["--accent-hover"], "#5588ff");
    }

    #[test]
    fn cleans_names_and_writes_safe_quoted_yaml() {
        assert_eq!(clean_scheme_name(" Bad<script> Ⅻ 😀 "), "Badscript Ⅻ");
        assert_eq!(clean_scheme_name(&"x".repeat(61)), "x".repeat(60));
        assert!(!is_font_name("x\"; } body { color: red"));
        assert!(is_font_name("Google Sans-2"));
        let mut scheme = ocean();
        scheme.name = "Bad<script>".into();
        scheme.palette.insert("base16".into(), json!("#AABBCC"));
        scheme.fonts.sans = Some("Google Sans".into());
        scheme.fonts.mono = Some("bad;font".into());
        let yaml = scheme_to_yaml(&scheme);
        assert!(yaml.starts_with("system: \"base24\"\nname: \"Badscript\"\nvariant: \"dark\"\npalette:\n  base00: \"#001122\""));
        assert!(yaml.contains("\n  base16: \"#aabbcc\"\nfonts:\n  sans: \"Google Sans\"\n"));
        assert!(!yaml.contains("mono"));
        assert_eq!(polarity_of("#ffffff"), Polarity::Light);
        assert_eq!(polarity_of("#000000"), Polarity::Dark);
    }
}
