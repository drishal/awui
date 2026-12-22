//! base16 / base24 schemes (`src/server/theme.ts` and `src/shared/theme-scheme.ts`):
//! the YAML a person or stylix writes, the CSS custom properties it becomes, and
//! the theme a page's first frame paints. Colours become CSS values, so only an
//! exact six-digit hex is accepted.
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

/// base00…base0F, in order: every scheme has them.
pub fn base16_keys() -> Vec<String> {
    (0..16).map(|i| format!("base0{:X}", i)).collect()
}

/// base10…base17: base24's extra brights, optional.
pub fn base24_keys() -> Vec<String> {
    (0..8).map(|i| format!("base1{i}")).collect()
}

pub const MAX_THEME_BYTES: u64 = 64 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Polarity {
    Dark,
    Light,
}

impl Polarity {
    pub fn as_str(self) -> &'static str {
        match self {
            Polarity::Dark => "dark",
            Polarity::Light => "light",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scheme {
    pub name: String,
    pub polarity: Polarity,
    /// `#rrggbb`, lower case, keyed base00…base0F (and base10…base17 for base24).
    pub palette: BTreeMap<String, String>,
    pub fonts_sans: Option<String>,
    pub fonts_mono: Option<String>,
}

/// A scheme problem the person has to fix.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThemeError(pub String);

impl std::fmt::Display for ThemeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ThemeError {}

// ---- colour math ---------------------------------------------------------------

fn to_rgb(hex: &str) -> [f64; 3] {
    let n = i64::from_str_radix(hex.trim_start_matches('#'), 16).unwrap_or(0);
    [
        ((n >> 16) & 255) as f64,
        ((n >> 8) & 255) as f64,
        (n & 255) as f64,
    ]
}

fn to_hex(rgb: [f64; 3]) -> String {
    let mut out = String::from("#");
    for c in rgb {
        out.push_str(&format!("{:02x}", c.round().clamp(0.0, 255.0) as u32));
    }
    out
}

pub fn luminance(hex: &str) -> f64 {
    let [r, g, b] = to_rgb(hex).map(|c| {
        let s = c / 255.0;
        if s <= 0.03928 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    });
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

pub fn contrast(a: &str, b: &str) -> f64 {
    let (x, y) = (luminance(a), luminance(b));
    let (hi, lo) = if x > y { (x, y) } else { (y, x) };
    (hi + 0.05) / (lo + 0.05)
}

fn mix(a: &str, b: &str, t: f64) -> String {
    let ca = to_rgb(a);
    let cb = to_rgb(b);
    to_hex([0, 1, 2].map(|i| ca[i] + (cb[i] - ca[i]) * t))
}

/// Move `fg` toward white or black until it reaches `min` against every background.
fn ensure(fg: &str, backgrounds: &[&str], min: f64, toward_light: bool) -> (String, bool) {
    let ok = |c: &str| backgrounds.iter().all(|bg| contrast(c, bg) >= min);
    if ok(fg) {
        return (fg.to_string(), false);
    }
    let target = if toward_light { "#ffffff" } else { "#000000" };
    let mut t = 0.05;
    while t <= 1.0001 {
        let candidate = mix(fg, target, t);
        if ok(&candidate) {
            return (candidate, true);
        }
        t += 0.05;
    }
    (target.to_string(), true)
}

/// The scheme's polarity when the file does not say: dark when its background is.
pub fn polarity_of(base00: &str) -> Polarity {
    if luminance(base00) < 0.5 {
        Polarity::Dark
    } else {
        Polarity::Light
    }
}

/// The scheme as the web UI's custom properties, every text and control role
/// checked against WCAG AA on the page, the cards, and the chip surface, and
/// nudged when short. The returned list names the roles that were nudged.
pub fn build_theme_vars(scheme: &Scheme) -> (Vec<(String, String)>, Vec<String>) {
    let p = &scheme.palette;
    let get = |key: &str| p.get(key).map(String::as_str).unwrap_or("#000000");
    let light = scheme.polarity == Polarity::Dark;
    let bg = get("base00");
    let surface = get("base01");
    let surface2 = get("base02");
    let mut adjusted = Vec::new();
    let mut role = |name: &str, color: &str, min: f64, against: &[&str]| {
        let (color, was) = ensure(color, against, min, light);
        if was {
            adjusted.push(name.to_string());
        }
        color
    };
    let accent = role("accent", get("base0D"), 3.0, &[bg, surface]);
    // The foreground that reads best on the accent: the page, base07, black, or white.
    let accent_fg = [bg, get("base07"), "#000000", "#ffffff"]
        .into_iter()
        .reduce(|best, c| {
            if contrast(c, &accent) > contrast(best, &accent) {
                c
            } else {
                best
            }
        })
        .unwrap_or(bg);
    let bright = |key: &str, fallback: &str| {
        p.get(key)
            .cloned()
            .unwrap_or_else(|| mix(fallback, get("base05"), 0.18))
    };
    let text2 = role("text-2", get("base04"), 5.0, &[bg, surface, surface2]);
    let muted_text = role(
        "muted-text",
        &mix(&text2, bg, 0.18),
        4.5,
        &[bg, surface, surface2],
    );
    let vars = vec![
        ("--bg".to_string(), bg.to_string()),
        ("--surface".to_string(), surface.to_string()),
        ("--surface-2".to_string(), get("base02").to_string()),
        ("--selection".to_string(), get("base02").to_string()),
        ("--border".to_string(), get("base02").to_string()),
        (
            "--control-border".to_string(),
            role("control-border", get("base03"), 3.0, &[bg]),
        ),
        (
            "--text".to_string(),
            role("text", get("base05"), 4.5, &[bg, surface, surface2]),
        ),
        ("--text-2".to_string(), text2),
        ("--muted-text".to_string(), muted_text),
        (
            "--muted".to_string(),
            role("muted", get("base03"), 3.0, &[bg, surface]),
        ),
        ("--inverse-bg".to_string(), get("base07").to_string()),
        ("--inverse-fg".to_string(), bg.to_string()),
        (
            "--danger".to_string(),
            role("danger", get("base08"), 4.5, &[bg, surface]),
        ),
        (
            "--orange".to_string(),
            role("orange", get("base09"), 4.5, &[bg, surface]),
        ),
        (
            "--warn".to_string(),
            role("warn", get("base0A"), 4.5, &[bg, surface]),
        ),
        (
            "--ok".to_string(),
            role("ok", get("base0B"), 4.5, &[bg, surface]),
        ),
        (
            "--info".to_string(),
            role("info", get("base0C"), 4.5, &[bg, surface]),
        ),
        ("--accent".to_string(), accent.clone()),
        ("--accent-fg".to_string(), accent_fg.to_string()),
        ("--accent-hover".to_string(), bright("base16", &accent)),
        (
            "--link".to_string(),
            role("link", get("base0D"), 4.5, &[bg, surface]),
        ),
        (
            "--thinking".to_string(),
            role("thinking", get("base0E"), 3.0, &[bg, surface]),
        ),
        (
            "--rare".to_string(),
            role("rare", get("base0A"), 4.5, &[bg, surface]),
        ),
        (
            "--brown".to_string(),
            role("brown", get("base0F"), 4.5, &[bg, surface]),
        ),
        (
            "--danger-hover".to_string(),
            bright("base12", get("base08")),
        ),
        ("--ok-hover".to_string(), bright("base14", get("base0B"))),
    ];
    (vars, adjusted)
}

// ---- parsing -------------------------------------------------------------------

/// A scheme name made safe to show: letters, digits, and a few marks, at most 60.
pub fn clean_scheme_name(raw: &str) -> String {
    raw.chars()
        .filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '.' | '_' | '(' | ')') || *c == '-')
        .collect::<String>()
        .trim()
        .chars()
        .take(60)
        .collect()
}

fn is_hex_color(value: &str) -> Option<String> {
    let hex = value.strip_prefix('#').unwrap_or(value);
    if hex.len() == 6 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
        Some(format!("#{}", hex.to_lowercase()))
    } else {
        None
    }
}

fn font_name_ok(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == ' ' || c == '-')
}

/// Quote a bare six-digit hex scalar, so YAML reads it as text: `base00: 001122`
/// would otherwise become the number 1122 and lose its leading zeros. The
/// TypeScript server parses with YAML's failsafe schema, where every scalar is a
/// string; this is the one place that difference matters.
fn preserve_hex_scalars(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        let (body, newline) = match line.strip_suffix('\n') {
            Some(body) => (body, "\n"),
            None => (line, ""),
        };
        let Some(colon) = body.find(':') else {
            out.push_str(line);
            continue;
        };
        let (key, rest) = body.split_at(colon);
        let value_part = &rest[1..];
        let trimmed = value_part.trim_start();
        let leading = &value_part[..value_part.len() - trimmed.len()];
        // A trailing comment starts at a `#` that has whitespace before it.
        let (value, comment) = match trimmed.find(" #") {
            Some(at) => (&trimmed[..at], &trimmed[at..]),
            None => (trimmed, ""),
        };
        let value = value.trim_end();
        let quoted = value.len() == 6
            && value.chars().all(|c| c.is_ascii_hexdigit())
            && is_hex_color(value).is_some();
        if quoted {
            out.push_str(&format!("{key}:{leading}\"{value}\"{comment}{newline}"));
        } else {
            out.push_str(line);
        }
    }
    out
}

fn scalar_text(value: &serde_norway::Value) -> Option<String> {
    match value {
        serde_norway::Value::String(s) => Some(s.clone()),
        serde_norway::Value::Number(n) => Some(n.to_string()),
        serde_norway::Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

/// A scheme from a parsed YAML document, with the TypeScript server's rejections.
pub fn scheme_from_doc(doc: &serde_norway::Value) -> Result<Scheme, ThemeError> {
    let map = doc
        .as_mapping()
        .ok_or_else(|| ThemeError("expected a YAML mapping".to_string()))?;
    let source = map
        .get("palette")
        .and_then(|p| p.as_mapping())
        .unwrap_or(map);
    let mut palette = BTreeMap::new();
    for key in base16_keys().into_iter().chain(base24_keys()) {
        match source.get(serde_norway::Value::String(key.clone())) {
            None => {
                if key.starts_with("base0") {
                    return Err(ThemeError(format!("missing {key}")));
                }
            }
            Some(value) => {
                let text = scalar_text(value)
                    .ok_or_else(|| ThemeError(format!("{key} is not a 6-digit hex color")))?;
                let color = is_hex_color(text.trim())
                    .ok_or_else(|| ThemeError(format!("{key} is not a 6-digit hex color")))?;
                palette.insert(key, color);
            }
        }
    }
    let raw_name = map
        .get("name")
        .and_then(scalar_text)
        .or_else(|| map.get("scheme").and_then(scalar_text))
        .unwrap_or_else(|| "Custom".to_string());
    let cleaned = clean_scheme_name(&raw_name);
    let name = if cleaned.is_empty() {
        "Custom".to_string()
    } else {
        cleaned
    };
    let variant = map
        .get("variant")
        .and_then(scalar_text)
        .unwrap_or_default()
        .to_lowercase();
    let polarity = match variant.as_str() {
        "dark" => Polarity::Dark,
        "light" => Polarity::Light,
        _ => polarity_of(
            palette
                .get("base00")
                .map(String::as_str)
                .unwrap_or("#000000"),
        ),
    };
    let mut fonts_sans = None;
    let mut fonts_mono = None;
    if let Some(fonts) = map.get("fonts").and_then(|f| f.as_mapping()) {
        if let Some(value) = fonts
            .get("sans")
            .and_then(scalar_text)
            .filter(|v| font_name_ok(v))
        {
            fonts_sans = Some(value);
        }
        if let Some(value) = fonts
            .get("mono")
            .and_then(scalar_text)
            .filter(|v| font_name_ok(v))
        {
            fonts_mono = Some(value);
        }
    }
    Ok(Scheme {
        name,
        polarity,
        palette,
        fonts_sans,
        fonts_mono,
    })
}

/// theme.yml, theme-library files, and the theme editor's JSON all read as a scheme.
pub fn parse_scheme(text: &str) -> Result<Scheme, ThemeError> {
    let preserved = preserve_hex_scalars(text);
    let doc: serde_norway::Value = match serde_norway::from_str(&preserved) {
        Ok(doc) => doc,
        Err(error) => {
            let first = error.to_string();
            let first = first.lines().next().unwrap_or("invalid YAML").to_string();
            return Err(ThemeError(format!("not valid YAML ({first})")));
        }
    };
    scheme_from_doc(&doc)
}

// ---- the served theme ----------------------------------------------------------

/// A scheme as the page applies it: its contrast-checked custom properties, its
/// background, and its fonts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThemeInfo {
    pub source: String,
    /// The theme library's id (`theme_scheme`) when the active scheme is one of its files;
    /// absent for theme.yml (`ThemeInfo::scheme?` in the protocol).
    pub scheme: Option<String>,
    pub name: Option<String>,
    pub polarity: Option<Polarity>,
    pub vars: Vec<(String, String)>,
    pub theme_color: Option<String>,
    pub fonts_sans: Option<String>,
    pub fonts_mono: Option<String>,
    pub problem: Option<String>,
}

impl ThemeInfo {
    pub fn none(problem: Option<String>) -> Self {
        Self {
            source: "none".to_string(),
            scheme: None,
            name: None,
            polarity: None,
            vars: Vec::new(),
            theme_color: None,
            fonts_sans: None,
            fonts_mono: None,
            problem,
        }
    }
    /// Name the library file this info came from (the protocol's `scheme?`).
    pub fn with_scheme(mut self, id: Option<String>) -> Self {
        self.scheme = id;
        self
    }
}

/// `log` for a line that is news: every page load reads the theme, and would repeat it.
fn say_once(line: &str, log: &dyn Fn(&str)) {
    static SAID: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
    let Ok(mut said) = SAID.lock() else { return log(line) };
    if said.iter().any(|before| before == line) { return }
    // A person editing their scheme makes many; the oldest may be said again.
    if said.len() == 32 { said.remove(0); }
    said.push(line.to_string());
    drop(said);
    log(line);
}

/// A scheme's info, logging the roles whose contrast was raised.
pub fn scheme_info(scheme: &Scheme, log: &dyn Fn(&str)) -> ThemeInfo {
    let (vars, adjusted) = build_theme_vars(scheme);
    if !adjusted.is_empty() {
        log(&format!(
            "theme: raised contrast for {} in \"{}\"",
            adjusted.join(", "),
            scheme.name
        ));
    }
    ThemeInfo {
        source: "file".to_string(),
        scheme: None,
        name: Some(scheme.name.clone()),
        polarity: Some(scheme.polarity),
        vars,
        theme_color: scheme.palette.get("base00").cloned(),
        fonts_sans: scheme.fonts_sans.clone(),
        fonts_mono: scheme.fonts_mono.clone(),
        problem: None,
    }
}

/// A scheme's custom properties as a stylesheet body, the fonts too, so the first
/// frame sets the same type.
pub fn css_of(info: &ThemeInfo) -> String {
    let mut lines: Vec<String> = info
        .vars
        .iter()
        .map(|(name, value)| format!("  {name}: {value};"))
        .collect();
    if let Some(sans) = &info.fonts_sans {
        lines.push(format!(
            "  --font-sans: \"{sans}\", system-ui, -apple-system, \"Segoe UI\", sans-serif;"
        ));
    }
    if let Some(mono) = &info.fonts_mono {
        lines.push(format!(
            "  --font-mono: \"{mono}\", ui-monospace, \"SFMono-Regular\", Menlo, monospace;"
        ));
    }
    format!(":root {{\n{}\n}}\n", lines.join("\n"))
}

/// The theme the first frame paints: its `data-theme` polarity and the stylesheet of
/// a stored scheme, or nothing to say when the device follows the system.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BootTheme {
    pub polarity: Option<Polarity>,
    pub css: Option<String>,
}

/// The boot attributes and stylesheet of the scheme in use (`bootThemeOf`).
pub fn boot_theme_of(choice: Option<&str>, info: Option<&ThemeInfo>) -> BootTheme {
    let stored = info.filter(|i| i.source == "file" && i.problem.is_none());
    let mode = match choice {
        Some("base16") | None => {
            if stored.is_some() {
                "scheme"
            } else {
                "system"
            }
        }
        Some(other) => other,
    };
    match (mode, stored) {
        ("scheme", Some(info)) => BootTheme {
            polarity: info.polarity.or(Some(Polarity::Dark)),
            css: Some(css_of(info)),
        },
        ("dark", _) => BootTheme {
            polarity: Some(Polarity::Dark),
            css: None,
        },
        ("light", _) => BootTheme {
            polarity: Some(Polarity::Light),
            css: None,
        },
        _ => BootTheme::default(),
    }
}

/// The stylesheet's own name, so a page never paints one scheme while fetching another.
pub fn theme_css_hash(css: &str) -> String {
    let digest = Sha256::digest(css.as_bytes());
    digest.iter().take(6).map(|b| format!("{b:02x}")).collect()
}

/// The shell with its theme written in: the attributes are markup and the scheme is a
/// stylesheet, never an inline style (the CSP refuses inline style and script).
pub fn boot_html(html: &str, theme: &BootTheme) -> String {
    let Some(polarity) = theme.polarity else {
        return html.to_string();
    };
    let attrs = format!(
        " data-theme=\"{}\"{}",
        polarity.as_str(),
        if theme.css.is_some() {
            " data-scheme=\"1\""
        } else {
            ""
        }
    );
    let link = match &theme.css {
        Some(css) => format!(
            "    <link rel=\"stylesheet\" id=\"theme-boot\" href=\"/theme.css?h={}\" />\n",
            theme_css_hash(css)
        ),
        None => String::new(),
    };
    // The <html> tag may carry attributes already; insert ours before its `>`.
    let with_attrs = match html.find("<html") {
        Some(start) => match html[start..].find('>') {
            Some(end) => {
                let at = start + end;
                let mut out = String::with_capacity(html.len() + attrs.len() + link.len());
                out.push_str(&html[..at]);
                out.push_str(&attrs);
                out.push_str(&html[at..]);
                out
            }
            None => html.to_string(),
        },
        None => html.to_string(),
    };
    match with_attrs.find("</head>") {
        Some(at) => {
            let mut out = String::with_capacity(with_attrs.len() + link.len());
            out.push_str(&with_attrs[..at]);
            out.push_str(&link);
            out.push_str("  </head>");
            out.push_str(&with_attrs[at + "</head>".len()..]);
            out
        }
        None => with_attrs,
    }
}

// ---- the store -----------------------------------------------------------------

/// The active scheme: the library theme config.yml selects, else theme.yml. Every
/// client reads it through `/api/theme`, so a switch reaches them all.
#[derive(Debug, Clone)]
pub struct ThemeStore {
    file: Option<PathBuf>,
    explicit: bool,
    library_dir: Option<PathBuf>,
    selected: Option<String>,
}

fn theme_id_ok(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 63
        && id.starts_with(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit())
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

impl ThemeStore {
    /// `selected` is config.yml's `theme_scheme`; the library is `themes/` beside
    /// config.yml, when there is a settings folder.
    pub fn new(
        file: PathBuf,
        explicit: bool,
        library_dir: Option<PathBuf>,
        selected: Option<String>,
    ) -> Self {
        Self {
            file: Some(file),
            explicit,
            library_dir,
            selected,
        }
    }

    /// theme.yml alone, when no settings folder is known.
    pub fn file_only(file: PathBuf) -> Self {
        Self {
            file: Some(file),
            explicit: false,
            library_dir: None,
            selected: None,
        }
    }

    fn log_none(log: &dyn Fn(&str), problem: Option<String>) -> ThemeInfo {
        if let Some(problem) = &problem {
            log(&format!("theme: {problem}; using built-in themes"));
        }
        ThemeInfo::none(problem)
    }

    /// theme.yml, re-resolved each call so a home-manager switch is picked up.
    pub fn file_theme(&self, log: &dyn Fn(&str)) -> ThemeInfo {
        let Some(file) = &self.file else {
            return Self::log_none(log, None);
        };
        let read = std::fs::symlink_metadata(file).and_then(|_| {
            let real = std::fs::canonicalize(file)?;
            let meta = std::fs::metadata(&real)?;
            Ok((real, meta))
        });
        let (real, meta) = match read {
            Ok(pair) => pair,
            Err(_) => {
                let problem = if self.explicit {
                    Some("THEME_FILE does not exist".to_string())
                } else {
                    None
                };
                return Self::log_none(log, problem);
            }
        };
        if !meta.is_file() {
            return Self::log_none(log, Some("theme file is not a regular file".to_string()));
        }
        if meta.len() > MAX_THEME_BYTES {
            return Self::log_none(log, Some("theme file is too large".to_string()));
        }
        match std::fs::read_to_string(&real) {
            Ok(text) => match parse_scheme(&text) {
                Ok(scheme) => scheme_info(&scheme, &|line| say_once(line, log)),
                Err(error) => Self::log_none(log, Some(format!("theme file rejected: {error}"))),
            },
            Err(_) => Self::log_none(log, Some("theme file is not readable".to_string())),
        }
    }

    /// One library file by id, or None when there is none or it cannot be read.
    pub fn library_theme(&self, id: &str, log: &dyn Fn(&str)) -> Option<ThemeInfo> {
        if !theme_id_ok(id) {
            return None;
        }
        let dir = self.library_dir.as_ref()?;
        let file = ["yml", "yaml"]
            .iter()
            .map(|ext| dir.join(format!("{id}.{ext}")))
            .find(|path| path.is_file())?;
        let real = std::fs::canonicalize(&file).ok()?;
        let meta = std::fs::metadata(&real).ok()?;
        if !meta.is_file() {
            return None;
        }
        if meta.len() > MAX_THEME_BYTES {
            return Some(ThemeInfo {
                problem: Some("the file is larger than 64 KB".to_string()),
                ..ThemeInfo::none(None)
            });
        }
        let text = std::fs::read_to_string(&real).ok()?;
        match parse_scheme(&text) {
            Ok(scheme) => Some(scheme_info(&scheme, &|line| say_once(line, log)).with_scheme(Some(id.to_string()))),
            Err(error) => Some(ThemeInfo {
                problem: Some(error.0),
                ..ThemeInfo::none(None)
            }),
        }
    }

    /// The active scheme: config.yml's library pick when it still parses, else theme.yml.
    pub fn get(&self, log: &dyn Fn(&str)) -> ThemeInfo {
        if let Some(id) = self.selected.as_deref() {
            if let Some(entry) = self.library_theme(id, log) {
                if entry.problem.is_none() {
                    return entry;
                }
                let fallback = self.file_theme(log);
                let why = format!(
                    "theme \"{id}\" is unusable ({})",
                    entry.problem.unwrap_or_default()
                );
                let problem = match fallback.problem {
                    Some(more) => Some(format!("{why}; {more}")),
                    None => Some(format!("{why}; using theme.yml")),
                };
                return ThemeInfo {
                    problem,
                    ..fallback
                };
            }
            if self.library_dir.is_some() {
                let fallback = self.file_theme(log);
                let used = if fallback.source == "file" {
                    "theme.yml"
                } else {
                    "the built-in themes"
                };
                let problem = format!("theme \"{id}\" is not in the theme library; using {used}");
                return ThemeInfo {
                    problem: Some(problem),
                    ..fallback
                };
            }
        }
        self.file_theme(log)
    }
}

impl ThemeStore {
    /// Set the library pick (config.yml's `theme_scheme`) before asking for the theme.
    pub fn with_selected(mut self, selected: Option<String>) -> Self {
        self.selected = selected;
        self
    }

    /// The file the store reads.
    pub fn file(&self) -> Option<&Path> {
        self.file.as_deref()
    }
}
