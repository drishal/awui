//! Server tokens as terminal colours. Derived frame faces preserve the server's roles.
use awui_client::ServerTheme;
use ratatui::style::Color;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Role {
    #[default]
    Text,
    Muted,
    Accent,
    Ok,
    Danger,
    Warn,
    Thinking,
    Link,
    Rare,
    CodeComment,
    CodeString,
    CodeNumber,
    CodeKeyword,
    CodeType,
    CodePlain,
    /// A surface's foreground roles retain their meaning on a different background.
    SurfaceText,
    SurfaceMuted,
    SurfaceBorder,
    RaisedText,
    RaisedMuted,
    RaisedBorder,
    InlineCode,
    /// What a call looked at, and what it changed (`tool-card.css`, "Tool rows by category").
    Info,
    Orange,
    /// The words of a changed line that differ, on a stronger wash of their own.
    AddedWord,
    RemovedWord,
    /// Reasoning: a true grey, set apart from the answer in themes whose muted ink is nearly its text.
    Thought,
    /// The lines that join a call to its children.
    Rail,
}

impl Role {
    pub fn is_code(self) -> bool { matches!(self, Role::CodeComment | Role::CodeString | Role::CodeNumber | Role::CodeKeyword | Role::CodeType | Role::CodePlain) }
}

/// True colour where the terminal advertises it, with explicit reduced-palette fallbacks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Depth { Truecolor, Ansi256, #[default] Ansi16 }

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Theme {
    pub background: Option<Color>,
    pub surface: Option<Color>,
    pub surface_2: Option<Color>,
    pub code_bg: Option<Color>,
    pub hairline: Option<Color>,
    pub accent_wash: Option<Color>,
    pub text: Option<Color>,
    pub muted: Option<Color>,
    pub accent: Option<Color>,
    pub ok: Option<Color>,
    pub danger: Option<Color>,
    pub warn: Option<Color>,
    pub thinking: Option<Color>,
    pub link: Option<Color>,
    pub orange: Option<Color>,
    pub info: Option<Color>,
    pub rare: Option<Color>,
    /// The one raised face: input, menus, requests. `None` below true colour, where shapes carry the layout.
    pub raised: Option<Color>,
    /// The focused row's face, and a sent prompt's: a smaller step than the input's.
    pub focused: Option<Color>,
    pub prompt: Option<Color>,
    pub thought: Option<Color>,
    pub rail: Option<Color>,
    /// Strings, numbers, keywords and types, readable on the page, on a code block and on a changed line.
    pub code: [Option<Color>; 4],
    /// Behind the changed words of an added and of a removed line.
    pub words: [Option<Color>; 2],
    /// Text behind an open dialog.
    pub behind: Option<Color>,
    /// The server names no theme, so these are awui's own colours.
    pub built_in: bool,
}

/// awui's own colours, the light and dark values of `src/web/styles/tokens.css`. A server without a
/// theme sends none, and a page without them would be one grey.
pub fn built_in(light: bool) -> ServerTheme {
    let values: [(&str, &str); 14] = if light {
        [("--bg", "#f2f3f6"), ("--surface", "#ffffff"), ("--surface-2", "#e8ecf1"), ("--text", "#0f1115"), ("--muted", "#5b6472"), ("--accent", "#4176e6"), ("--ok", "#15803d"), ("--danger", "#c81e1e"), ("--warn", "#b45309"), ("--thinking", "#6d4fc2"), ("--link", "#2f5fcc"), ("--orange", "#c2410c"), ("--rare", "#8a5a00"), ("--info", "#0e7490")]
    } else {
        [("--bg", "#0e1014"), ("--surface", "#171a20"), ("--surface-2", "#22262e"), ("--text", "#f5f6f7"), ("--muted", "#979da6"), ("--accent", "#7aaaff"), ("--ok", "#4ed17e"), ("--danger", "#f87171"), ("--warn", "#f7ad31"), ("--thinking", "#b69cff"), ("--link", "#8ab6ff"), ("--orange", "#fb923c"), ("--rare", "#d29922"), ("--info", "#5ccfe6")]
    };
    ServerTheme { source: "built-in".into(), polarity: Some(if light { "light" } else { "dark" }.into()), vars: values.map(|(key, value)| (key.into(), value.into())).into(), ..Default::default() }
}

impl Theme {
    pub fn from_server(server: Option<&ServerTheme>) -> Theme {
        let depth = terminal_depth(|name| std::env::var(name).ok().as_deref().map(str::to_owned));
        Self::from_server_at(server, depth)
    }

    pub fn from_server_at(server: Option<&ServerTheme>, depth: Depth) -> Theme {
        let Some(server) = server.filter(|theme| !theme.vars.is_empty()) else { return Self { built_in: true, ..Self::from_server_at(Some(&built_in(false)), depth) } };
        let colour = |name: &str| server.vars.get(name).and_then(|value| hex(value));
        let background = colour("--bg");
        let surface = colour("--surface");
        let text = colour("--text");
        let accent = colour("--accent");
        let surface_2 = colour("--surface-2").or_else(|| mix(surface, text, 8)).or(background);
        let hairline = colour("--hairline").or_else(|| mix(background, text, 13));
        let accent_wash = mix(surface_2, accent, 12).or(surface_2).or(surface);
        // A theme's surface can be a hair off its page, or darker than it: the faces are measured, not trusted.
        let (raised, prompt) = faces(background, text, surface, surface_2);
        // A reduced palette cannot hold these close greys, so it paints no face at all.
        let paint = |color: Option<Color>| color.filter(|_| depth == Depth::Truecolor);
        let ink = |color: Option<Color>| color.filter(|_| depth == Depth::Truecolor);
        // The server measures its colours against its page and cards; here they are also words on the input and on a changed line.
        let (ok, danger) = (colour("--ok"), colour("--danger"));
        let muted = colour("--muted-text").or_else(|| colour("--muted"));
        let thinking = colour("--thinking").or(accent);
        let changed = [mix(background, ok, CHANGED), mix(background, danger, CHANGED)];
        let code_bg = colour("--code-bg").or(prompt);
        let word = |color| readable(color, text, &[background, surface, raised, prompt]);
        let code = |color| readable(color, text, &[background, code_bg, changed[0], changed[1]]);
        let words = |color| (CHANGED..=34).rev().map(|share| mix(background, color, share)).find(|face| contrast(*face, text).is_none_or(|ratio| ratio >= WORDS)).flatten();
        Theme {
            background: paint(background),
            surface: paint(surface),
            surface_2: paint(surface_2),
            code_bg: paint(code_bg),
            hairline: hairline.filter(|_| depth != Depth::Ansi16).map(|color| reduce(color, depth)),
            accent_wash: paint(accent_wash),
            text: ink(text),
            muted: muted.filter(|_| depth != Depth::Ansi16).map(|color| reduce(color, depth)),
            accent: word(accent).map(|color| if depth == Depth::Ansi16 { Color::Blue } else { reduce(color, depth) }),
            ok: ok.map(|color| if depth == Depth::Ansi16 { Color::Green } else { reduce(color, depth) }),
            danger: danger.map(|color| if depth == Depth::Ansi16 { Color::Red } else { reduce(color, depth) }),
            warn: colour("--warn").map(|color| if depth == Depth::Ansi16 { Color::Yellow } else { reduce(color, depth) }),
            thinking: word(thinking).map(|color| reduce(color, depth)),
            link: colour("--link").map(|color| reduce(color, depth)),
            orange: colour("--orange").map(|color| reduce(color, depth)),
            info: colour("--info").map(|color| reduce(color, depth)),
            rare: colour("--rare").or(accent).map(|color| reduce(color, depth)),
            raised: paint(raised),
            focused: paint(mix(raised, accent, 16).or(raised)),
            prompt: paint(prompt),
            thought: grey(muted, background).filter(|_| depth != Depth::Ansi16).map(|color| reduce(color, depth)),
            rail: (1..=100).map(|share| mix(background, muted, share)).find(|rail| contrast(*rail, background).is_some_and(|ratio| ratio >= 3.0)).flatten().filter(|_| depth != Depth::Ansi16).map(|color| reduce(color, depth)),
            code: [ok, colour("--orange"), thinking, colour("--info")].map(|color| code(color).map(|color| reduce(color, depth))),
            words: [paint(words(ok)), paint(words(danger))],
            behind: ink(mix(background, text, 50)),
            built_in: false,
        }
    }

    /// The colours an agent's page is drawn in, so it sits in this terminal as it does in the web UI.
    /// A reduced palette knows no exact colours; the page then keeps its own.
    pub fn paper(&self) -> crate::images::Paper {
        let light = matches!(self.background, Some(Color::Rgb(r, g, b)) if u32::from(r) * 299 + u32::from(g) * 587 + u32::from(b) * 114 > 127_500);
        let named = [("--bg", self.background), ("--surface", self.surface), ("--surface-2", self.surface_2), ("--border", self.hairline), ("--text", self.text), ("--muted", self.muted), ("--accent", self.accent), ("--link", self.link),
            ("--ok", self.ok), ("--danger", self.danger), ("--warn", self.warn), ("--orange", self.orange), ("--thinking", self.thinking)];
        crate::images::Paper { appearance: if light { "light" } else { "dark" }, variables: named.into_iter().filter_map(|(name, colour)| match colour? { Color::Rgb(r, g, b) => Some((name, format!("#{r:02x}{g:02x}{b:02x}"))), _ => None }).collect() }
    }

    /// Match awui's own colours to a light or a dark terminal. A theme the server names stays as it is.
    pub fn follow_terminal(&mut self, background: (u8, u8, u8)) {
        if !self.built_in { return; }
        let (r, g, b) = (u32::from(background.0), u32::from(background.1), u32::from(background.2));
        if r * 299 + g * 587 + b * 114 <= 127_500 { return; }
        let depth = terminal_depth(|name| std::env::var(name).ok());
        *self = Self { built_in: true, ..Self::from_server_at(Some(&built_in(true)), depth) };
    }

    pub fn colour(&self, role: Role) -> Option<Color> {
        match role {
            Role::Text | Role::RaisedText | Role::InlineCode | Role::CodePlain => self.text,
            Role::Muted | Role::RaisedMuted => self.muted.or(self.text),
            Role::Accent => self.accent.or(self.text),
            Role::Ok => self.ok.or(self.text),
            Role::Danger => self.danger.or(self.text),
            Role::Warn => self.warn.or(self.text),
            Role::Thinking => self.thinking.or(self.accent).or(self.text),
            Role::Link => self.link.or(self.accent).or(self.text),
            Role::Rare => self.rare.or(self.accent).or(self.text),
            Role::CodeComment => self.muted.or(self.text),
            Role::Thought => self.thought.or(self.muted).or(self.text),
            Role::Rail => self.rail.or(self.muted).or(self.text),
            Role::CodeString => self.code[0].or(self.ok).or(self.text),
            Role::CodeNumber => self.code[1].or(self.orange).or(self.warn).or(self.text),
            Role::CodeKeyword => self.code[2].or(self.thinking).or(self.accent).or(self.text),
            Role::CodeType => self.code[3].or(self.info).or(self.link).or(self.accent).or(self.text),
            Role::Info => self.info.or(self.link).or(self.accent).or(self.text),
            Role::Orange => self.orange.or(self.warn).or(self.text),
            // On its wash a changed word reads in the text colour; without one the colour has to say it.
            Role::AddedWord => if self.background_for(role).is_some() { self.text } else { self.ok.or(self.text) },
            Role::RemovedWord => if self.background_for(role).is_some() { self.text } else { self.danger.or(self.text) },
            Role::SurfaceText => self.text,
            Role::SurfaceMuted => self.muted.or(self.text),
            Role::SurfaceBorder | Role::RaisedBorder => self.hairline(),
        }
    }

    /// The only cell-owned face is inline code; rows and panels paint their own.
    pub fn background_for(&self, role: Role) -> Option<Color> {
        match role {
            Role::InlineCode => self.code_bg.or_else(|| mix_fraction(self.surface_2.or(self.surface), self.background, 0.45)),
            Role::AddedWord => self.words[0],
            Role::RemovedWord => self.words[1],
            _ => None,
        }
    }

    /// The wash behind an added or a removed line. A reduced palette has none; the sign carries it there.
    pub fn changed(&self, added: bool) -> Option<Color> { mix(self.background, if added { self.ok } else { self.danger }, CHANGED) }

    pub fn hairline(&self) -> Option<Color> { self.hairline.or_else(|| mix_fraction(self.text, self.background, 0.13)) }
}

/// The input's face, which menus and dialogs share, and the smaller step a sent prompt and a block of code take.
/// On a dark page both are lighter than it. On a light one the input may be white paper, and a prompt is always the darker step.
fn faces(page: Option<Color>, ink: Option<Color>, surface: Option<Color>, surface_2: Option<Color>) -> (Option<Color>, Option<Color>) {
    let light = page.and_then(luminance) > ink.and_then(luminance);
    let (far, near) = if light { (1.1, 1.06) } else { (1.24, 1.12) };
    let inkward = |face: &Option<Color>| (face.and_then(luminance) > page.and_then(luminance)) != light;
    let off = |face: &Option<Color>, ratio: f64| contrast(*face, page).is_some_and(|contrast| contrast >= ratio);
    let step = |toward: Option<Color>, ratio: f64| (1..=100).map(|share| mix(page, toward, share)).find(|face| off(face, ratio)).flatten();
    // The theme's own card colour when it is far enough off the page, else only as much of its stronger one as that takes.
    let raised = Some(surface).filter(|face| off(face, far) && (light || inkward(face))).flatten()
        .or_else(|| step(surface_2.filter(|_| inkward(&surface_2)), far)).or_else(|| step(ink, far)).or(surface);
    let tint = [raised, surface_2].into_iter().find(|face| inkward(face)).flatten();
    (raised, step(tint, near).or_else(|| step(ink, near)).or(raised))
}

/// How much of its colour a changed line's wash holds, and the contrast words need (WCAG AA).
const CHANGED: u16 = 13;
const WORDS: f64 = 4.5;

/// A colour moved toward the text only as far as it takes to be read on every face it is written on.
fn readable(color: Option<Color>, text: Option<Color>, faces: &[Option<Color>]) -> Option<Color> {
    let clear = |ink: &Option<Color>| faces.iter().all(|face| contrast(*ink, *face).is_none_or(|ratio| ratio >= WORDS));
    (0..=100).step_by(4).map(|share| mix(color, text, share)).find(clear).unwrap_or(text).or(color)
}

/// Reasoning's grey: as light as the muted ink but with no hue, and stepped toward the page while it stays easy to read.
fn grey(muted: Option<Color>, page: Option<Color>) -> Option<Color> {
    let light = luminance(muted?)?;
    let grey = (0..=255).map(|level| Color::Rgb(level, level, level)).min_by(|a, b| (luminance(*a).unwrap_or(0.0) - light).abs().total_cmp(&(luminance(*b).unwrap_or(0.0) - light).abs()));
    (0..=60).rev().map(|share| mix(grey, page, share)).find(|ink| contrast(*ink, page).is_some_and(|ratio| ratio >= 5.0)).flatten().or(grey).or(muted)
}

/// The WCAG contrast of two colours.
fn contrast(one: Option<Color>, other: Option<Color>) -> Option<f64> {
    let (one, other) = (luminance(one?)?, luminance(other?)?);
    Some((one.max(other) + 0.05) / (one.min(other) + 0.05))
}

/// WCAG relative luminance, for colours the terminal is told exactly.
fn luminance(colour: Color) -> Option<f64> {
    let Color::Rgb(r, g, b) = colour else { return None };
    let part = |value: u8| { let value = f64::from(value) / 255.0; if value <= 0.03928 { value / 12.92 } else { ((value + 0.055) / 1.055).powf(2.4) } };
    Some(0.2126 * part(r) + 0.7152 * part(g) + 0.0722 * part(b))
}

/// Mix one supplied theme token into another, as the web's colour-mix rules do.
pub fn mix_fraction(from: Option<Color>, into: Option<Color>, share: f64) -> Option<Color> {
    let (Color::Rgb(r1, g1, b1), Color::Rgb(r2, g2, b2)) = (from?, into?) else { return None };
    let blend = |a: u8, b: u8| (a as f64 * share + b as f64 * (1.0 - share)).round() as u8;
    Some(Color::Rgb(blend(r1, r2), blend(g1, g2), blend(b1, b2)))
}

/// COLORTERM is the explicit true-colour opt-in; TERM's 256 suffix selects the indexed fallback.
pub fn terminal_depth(get: impl Fn(&str) -> Option<String>) -> Depth {
    let colorterm = get("COLORTERM").unwrap_or_default().to_ascii_lowercase();
    if matches!(colorterm.as_str(), "truecolor" | "24bit") || get("TERM").is_some_and(|term| term.to_ascii_lowercase().contains("truecolor")) { return Depth::Truecolor; }
    if get("TERM").is_some_and(|term| term.contains("256")) { Depth::Ansi256 } else { Depth::Ansi16 }
}

/// A role mix is opaque over its base, unlike CSS's transparent hairline on an unknown backdrop.
pub fn mix(base: Option<Color>, ink: Option<Color>, ink_percent: u16) -> Option<Color> {
    let (Color::Rgb(br, bg, bb), Color::Rgb(ir, ig, ib)) = (base?, ink?) else { return None };
    let channel = |base: u8, ink: u8| ((u16::from(base) * (100 - ink_percent) + u16::from(ink) * ink_percent + 50) / 100) as u8;
    Some(Color::Rgb(channel(br, ir), channel(bg, ig), channel(bb, ib)))
}

fn reduce(color: Color, depth: Depth) -> Color {
    match (color, depth) {
        (Color::Rgb(r, g, b), Depth::Ansi256) => Color::Indexed(ansi256(r, g, b)),
        (Color::Rgb(r, g, b), Depth::Ansi16) => ansi16(r, g, b),
        _ => color,
    }
}

fn ansi256(r: u8, g: u8, b: u8) -> u8 {
    let gray = (u16::from(r) + u16::from(g) + u16::from(b)) / 3;
    let gray_index = (gray.saturating_sub(8) / 10).min(23) as u8;
    let gray_value = 8 + u16::from(gray_index) * 10;
    let far = |a: u8, b: u16| u32::from(u16::from(a).abs_diff(b)).pow(2);
    let level = |value: u8| if value < 48 { 0 } else if value < 115 { 1 } else { ((u16::from(value) - 35) / 40).min(5) as u8 };
    let (ri, gi, bi) = (level(r), level(g), level(b));
    let cube = |level: u8| if level == 0 { 0 } else { 55 + 40 * u16::from(level) };
    let cube_error = far(r, cube(ri)) + far(g, cube(gi)) + far(b, cube(bi));
    let gray_error = far(r, gray_value) + far(g, gray_value) + far(b, gray_value);
    if gray_error < cube_error { 232 + gray_index } else { 16 + 36 * ri + 6 * gi + bi }
}

fn ansi16(r: u8, g: u8, b: u8) -> Color {
    let bright = u16::from(r).max(u16::from(g)).max(u16::from(b)) > 170;
    let threshold = if bright { 100 } else { 65 };
    let red = r >= threshold;
    let green = g >= threshold;
    let blue = b >= threshold;
    match (bright, red, green, blue) {
        (false, false, false, false) => Color::Black,
        (false, true, false, false) => Color::Red,
        (false, false, true, false) => Color::Green,
        (false, true, true, false) => Color::Yellow,
        (false, false, false, true) => Color::Blue,
        (false, true, false, true) => Color::Magenta,
        (false, false, true, true) => Color::Cyan,
        (false, true, true, true) => Color::Gray,
        (true, false, false, false) => Color::DarkGray,
        (true, true, false, false) => Color::LightRed,
        (true, false, true, false) => Color::LightGreen,
        (true, true, true, false) => Color::LightYellow,
        (true, false, false, true) => Color::LightBlue,
        (true, true, false, true) => Color::LightMagenta,
        (true, false, true, true) => Color::LightCyan,
        (true, true, true, true) => Color::White,
    }
}

/// Only an explicit RGB token is accepted. Named colours would replace the
/// terminal's defaults with guesses, so `red`, `rgb()`, and invalid text stay absent.
pub fn hex(value: &str) -> Option<Color> {
    let digits = value.strip_prefix('#')?;
    if digits.len() != 6 || !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) { return None; }
    let at = |offset: usize| u8::from_str_radix(digits.get(offset..offset + 2)?, 16).ok();
    Some(Color::Rgb(at(0)?, at(2)?, at(4)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn server_tokens_derive_the_frame_without_inventing_a_palette() {
        let server = ServerTheme {
            vars: [
                ("--bg".into(), "#000000".into()), ("--surface".into(), "#202020".into()),
                ("--text".into(), "#ffffff".into()), ("--accent".into(), "#abcdef".into()),
            ].into(),
            ..ServerTheme::default()
        };
        let theme = Theme::from_server_at(Some(&server), Depth::Truecolor);
        assert_eq!(theme.background, Some(Color::Rgb(0, 0, 0)));
        assert_eq!(theme.colour(Role::Accent), Some(Color::Rgb(0xab, 0xcd, 0xef)));
        assert_eq!(theme.surface_2, Some(Color::Rgb(50, 50, 50)));
        assert_eq!(theme.hairline, Some(Color::Rgb(33, 33, 33)));
        assert_eq!(theme.accent_wash, Some(Color::Rgb(65, 69, 73)));
        assert_eq!(theme.colour(Role::Danger), theme.text);
        assert_eq!(theme.colour(Role::CodePlain), theme.text, "a light page in a dark terminal would lose its plain code");
        assert_eq!(hex("#12xy00"), None);
        assert_eq!(hex("red"), None);
    }

    #[test]
    fn explicit_surface_roles_win_and_every_depth_stays_terminal_native() {
        let server = ServerTheme {
            vars: [("--bg".into(), "#0e1014".into()), ("--surface".into(), "#171a20".into()), ("--surface-2".into(), "#22262e".into())].into(), ..Default::default()
        };
        assert_eq!(Theme::from_server_at(Some(&server), Depth::Truecolor).surface_2, Some(Color::Rgb(0x22, 0x26, 0x2e)));
        let reduced = Theme::from_server_at(Some(&server), Depth::Ansi256);
        assert_eq!((reduced.raised, reduced.focused, reduced.prompt, reduced.behind), (None, None, None, None), "a reduced palette paints no faces");
        assert!(!theme_ansi16_is_rgb(&server));
        assert_eq!(terminal_depth(|name| (name == "COLORTERM").then(|| "truecolor".into())), Depth::Truecolor);
        assert_eq!(terminal_depth(|name| (name == "TERM").then(|| "xterm-256color".into())), Depth::Ansi256);
        assert_eq!(terminal_depth(|_| None), Depth::Ansi16);
        assert_eq!(Theme::from_server_at(None, Depth::Ansi256).background, None);
    }

    #[test]
    fn the_input_and_a_prompt_stand_off_the_page_in_every_theme() {
        let named = |vars: &[(&str, &str)]| ServerTheme { vars: vars.iter().map(|(key, value)| ((*key).into(), (*value).into())).collect(), ..Default::default() };
        // Catppuccin Mocha's surface is darker than its page, and Latte's is a hair off it.
        let mocha = named(&[("--bg", "#1e1e2e"), ("--surface", "#181825"), ("--surface-2", "#313244"), ("--text", "#cdd6f4"), ("--muted-text", "#9c9ea8"), ("--accent", "#89b4fa")]);
        let latte = named(&[("--bg", "#eff1f5"), ("--surface", "#e6e9ef"), ("--surface-2", "#ccd0da"), ("--text", "#4c4f69"), ("--muted-text", "#5c5f77"), ("--accent", "#1e66f5")]);
        let flat = named(&[("--bg", "#101010"), ("--surface", "#101010"), ("--text", "#eeeeee"), ("--muted-text", "#aaaaaa"), ("--accent", "#7aaaff")]);
        for (name, server, light) in [("built-in dark", built_in(false), false), ("built-in light", built_in(true), true), ("mocha", mocha, false), ("latte", latte, true), ("flat", flat, false)] {
            let theme = Theme::from_server_at(Some(&server), Depth::Truecolor);
            let off = |face| contrast(face, theme.background).expect("true colours");
            let (far, near) = if light { (1.1, 1.06) } else { (1.24, 1.12) };
            assert!(off(theme.raised) >= far && off(theme.prompt) >= near, "{name}: {} {}", off(theme.raised), off(theme.prompt));
            assert!(off(theme.prompt) < off(theme.raised), "{name}: a prompt is quieter than the input");
            for (face, words) in [(theme.raised, "input"), (theme.prompt, "prompt")] { assert!(contrast(face, theme.muted).expect("ink") >= 4.5, "{name}: muted words on the {words}"); }
            assert_ne!(theme.focused, theme.raised, "{name}");
        }
    }

    #[test]
    fn a_server_without_a_theme_still_gets_colours_that_suit_the_terminal() {
        let mut theme = Theme::from_server_at(Some(&ServerTheme { source: "none".into(), ..Default::default() }), Depth::Truecolor);
        assert_eq!(theme.colour(Role::Accent), Some(Color::Rgb(0x7a, 0xaa, 0xff)));
        assert!(theme.raised.is_some() && theme.colour(Role::Muted) != theme.colour(Role::Text));
        let dark = theme.clone();
        theme.follow_terminal((30, 30, 46));
        assert_eq!(theme, dark, "a dark terminal keeps the dark colours");
        theme.follow_terminal((250, 250, 245));
        assert_ne!(theme.colour(Role::Accent), dark.colour(Role::Accent));
        let mut named = Theme::from_server_at(Some(&built_in(false)), Depth::Truecolor);
        let before = named.clone();
        named.follow_terminal((255, 255, 255));
        assert_eq!(named, before, "the server's own theme wins over the terminal");
    }

    #[test]
    fn every_word_reads_on_the_face_it_is_written_on_in_every_palette() {
        let scheme = |colors: &str| { let mut vars = String::from("name: t\npalette:\n"); for (at, color) in colors.split(' ').enumerate() { vars += &format!("  base{at:02X}: \"{color}\"\n"); }
            ServerTheme { vars: awui_core::theme::build_theme_vars(&awui_core::theme::parse_scheme(&vars).expect("scheme")).0.into_iter().collect(), ..Default::default() } };
        let nord = scheme("2e3440 3b4252 434c5e 4c566a d8dee9 e5e9f0 eceff4 8fbcbb bf616a d08770 ebcb8b a3be8c 88c0d0 81a1c1 b48ead 5e81ac");
        let latte = scheme("eff1f5 e6e9ef ccd0da bcc0cc acb0be 4c4f69 dc8a78 7287fd d20f39 fe640b df8e1d 40a02b 179299 1e66f5 8839ef dd7878");
        let solarized = scheme("fdf6e3 eee8d5 93a1a1 839496 657b83 586e75 073642 002b36 dc322f cb4b16 b58900 859900 2aa198 268bd2 6c71c4 d33682");
        for (name, server) in [("dark", built_in(false)), ("light", built_in(true)), ("nord", nord), ("latte", latte), ("solarized", solarized)] {
            let theme = Theme::from_server_at(Some(&server), Depth::Truecolor);
            let reads = |role: Role, face: Option<Color>| { let ratio = contrast(theme.colour(role), face).expect("true colours"); assert!(ratio >= WORDS, "{name}: {role:?} is {ratio:.2} on {face:?}"); };
            for role in [Role::Text, Role::Muted, Role::Thought, Role::Accent, Role::Thinking, Role::Ok, Role::Danger, Role::Warn] { reads(role, theme.background); }
            for role in [Role::Accent, Role::Thinking] { reads(role, theme.raised); }
            for role in [Role::CodeString, Role::CodeNumber, Role::CodeKeyword, Role::CodeType, Role::CodePlain] { for added in [true, false] { reads(role, theme.changed(added)); } }
            for role in [Role::AddedWord, Role::RemovedWord] { reads(role, theme.background_for(role)); }
            assert!(matches!(theme.thought, Some(Color::Rgb(r, g, b)) if r.abs_diff(g) < 24 && g.abs_diff(b) < 24), "{name}: thoughts are grey");
            // A colour far from every grey once overflowed the search for its nearest indexed one.
            Theme::from_server_at(Some(&server), Depth::Ansi256);
            let plain = Theme::from_server_at(Some(&server), Depth::Ansi16);
            assert_eq!([Role::Ok, Role::Danger, Role::Warn].map(|role| plain.colour(role)), [Some(Color::Green), Some(Color::Red), Some(Color::Yellow)], "{name}");
        }
        assert_eq!((ansi256(0, 0, 0), ansi256(0x1e, 0x66, 0xf5), ansi256(255, 255, 255)), (16, 27, 231));
    }

    fn theme_ansi16_is_rgb(server: &ServerTheme) -> bool {
        matches!(Theme::from_server_at(Some(server), Depth::Ansi16).background, Some(Color::Rgb(_, _, _)))
    }
}
