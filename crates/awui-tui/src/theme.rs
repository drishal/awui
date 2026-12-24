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
    pub rare: Option<Color>,
}

impl Theme {
    pub fn from_server(server: Option<&ServerTheme>) -> Theme {
        let depth = terminal_depth(|name| std::env::var(name).ok().as_deref().map(str::to_owned));
        Self::from_server_at(server, depth)
    }

    pub fn from_server_at(server: Option<&ServerTheme>, depth: Depth) -> Theme {
        let Some(server) = server.filter(|theme| !theme.vars.is_empty()) else { return Theme::default() };
        let colour = |name: &str| server.vars.get(name).and_then(|value| hex(value));
        let background = colour("--bg");
        let surface = colour("--surface");
        let text = colour("--text");
        let accent = colour("--accent");
        let surface_2 = colour("--surface-2").or_else(|| mix(surface, text, 8)).or(background);
        let hairline = colour("--hairline").or_else(|| mix(background, text, 13));
        let accent_wash = mix(surface_2, accent, 12).or(surface_2).or(surface);
        Theme {
            background: background.map(|color| reduce(color, depth)),
            surface: surface.map(|color| reduce(color, depth)),
            surface_2: surface_2.map(|color| reduce(color, depth)),
            code_bg: colour("--code-bg").map(|color| reduce(color, depth)),
            hairline: hairline.map(|color| reduce(color, depth)),
            accent_wash: accent_wash.map(|color| reduce(color, depth)),
            text: text.map(|color| reduce(color, depth)),
            muted: colour("--muted-text").or_else(|| colour("--muted")).map(|color| reduce(color, depth)),
            accent: accent.map(|color| reduce(color, depth)),
            ok: colour("--ok").map(|color| reduce(color, depth)),
            danger: colour("--danger").map(|color| reduce(color, depth)),
            warn: colour("--warn").map(|color| reduce(color, depth)),
            thinking: colour("--thinking").or(accent).map(|color| reduce(color, depth)),
            link: colour("--link").map(|color| reduce(color, depth)),
            orange: colour("--orange").map(|color| reduce(color, depth)),
            rare: colour("--rare").or(accent).map(|color| reduce(color, depth)),
        }
    }

    pub fn colour(&self, role: Role) -> Option<Color> {
        match role {
            Role::Text | Role::RaisedText | Role::InlineCode => self.text,
            Role::Muted | Role::RaisedMuted => self.muted.or(self.text),
            Role::Accent => self.accent.or(self.text),
            Role::Ok => self.ok.or(self.text),
            Role::Danger => self.danger.or(self.text),
            Role::Warn => self.warn.or(self.text),
            Role::Thinking => self.thinking.or(self.accent).or(self.text),
            Role::Link => self.link.or(self.accent).or(self.text),
            Role::Rare => self.rare.or(self.accent).or(self.text),
            Role::CodeComment => self.muted.or(self.text),
            Role::CodeString => self.ok.or(self.text),
            Role::CodeNumber => self.orange.or(self.warn).or(self.text),
            Role::CodeKeyword => self.thinking.or(self.accent).or(self.text),
            Role::CodeType => self.rare.or(self.accent).or(self.text),
            Role::CodePlain => None,
            Role::SurfaceText => self.text,
            Role::SurfaceMuted => self.muted.or(self.text),
            Role::SurfaceBorder | Role::RaisedBorder => self.hairline(),
        }
    }

    /// Filled roles let the existing one-line renderer paint a card without knowing the frame.
    pub fn surface_for(&self, role: Role) -> Option<Color> {
        match role {
            Role::RaisedText | Role::RaisedMuted | Role::RaisedBorder => Some(self.surface_2.unwrap_or_else(|| self.fallback_surface(true))),
            Role::InlineCode => self.code_bg.or_else(|| mix_fraction(self.surface_2.or(self.surface), self.background, 0.45)),
            _ => None,
        }
    }

    /// Cards use only their background from a surface role; semantic foregrounds stay semantic.
    pub fn background_for(&self, role: Role) -> Option<Color> {
        match role {
            Role::SurfaceText | Role::SurfaceMuted | Role::SurfaceBorder => Some(self.surface.unwrap_or_else(|| self.fallback_surface(false))),
            Role::RaisedText | Role::RaisedMuted | Role::RaisedBorder => Some(self.surface_2.unwrap_or_else(|| self.fallback_surface(true))),
            _ => None,
        }
    }

    fn fallback_surface(&self, raised: bool) -> Color {
        mix_fraction(self.text, self.background, if raised { 0.06 } else { 0.025 }).unwrap_or(Color::Reset)
    }

    pub fn hairline(&self) -> Option<Color> { self.hairline.or_else(|| mix_fraction(self.text, self.background, 0.13)) }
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
    let level = |value: u8| if value < 48 { 0 } else if value < 115 { 1 } else { ((u16::from(value) - 35) / 40).min(5) as u8 };
    let (ri, gi, bi) = (level(r), level(g), level(b));
    let cube = |level: u8| if level == 1 { 95_u16 } else { 55 + 40 * u16::from(level) };
    let cube_error = (u16::from(r).abs_diff(cube(ri))).pow(2) + (u16::from(g).abs_diff(cube(gi))).pow(2) + (u16::from(b).abs_diff(cube(bi))).pow(2);
    let gray_error = 3 * (u16::from(r).abs_diff(gray_value)).pow(2) + 3 * (u16::from(g).abs_diff(gray_value)).pow(2) + 3 * (u16::from(b).abs_diff(gray_value)).pow(2);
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
        assert_eq!(hex("#12xy00"), None);
        assert_eq!(hex("red"), None);
        assert_eq!(theme.background_for(Role::SurfaceText), Some(Color::Rgb(32, 32, 32)));
        assert_eq!(theme.surface_for(Role::Text), None);
    }

    #[test]
    fn explicit_surface_roles_win_and_every_depth_stays_terminal_native() {
        let server = ServerTheme {
            vars: [("--bg".into(), "#0e1014".into()), ("--surface".into(), "#171a20".into()), ("--surface-2".into(), "#22262e".into())].into(), ..Default::default()
        };
        assert_eq!(Theme::from_server_at(Some(&server), Depth::Truecolor).surface_2, Some(Color::Rgb(0x22, 0x26, 0x2e)));
        assert_eq!(Theme::from_server_at(Some(&server), Depth::Ansi256).surface_2, Some(Color::Indexed(ansi256(0x22, 0x26, 0x2e))));
        assert!(!theme_ansi16_is_rgb(&server));
        assert_eq!(terminal_depth(|name| (name == "COLORTERM").then(|| "truecolor".into())), Depth::Truecolor);
        assert_eq!(terminal_depth(|name| (name == "TERM").then(|| "xterm-256color".into())), Depth::Ansi256);
        assert_eq!(terminal_depth(|_| None), Depth::Ansi16);
        assert_eq!(Theme::from_server_at(None, Depth::Ansi256).background, None);
    }

    fn theme_ansi16_is_rgb(server: &ServerTheme) -> bool {
        matches!(Theme::from_server_at(Some(server), Depth::Ansi16).background, Some(Color::Rgb(_, _, _)))
    }
}
