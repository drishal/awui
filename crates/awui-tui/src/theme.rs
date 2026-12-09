//! Server tokens as terminal colours. A missing or malformed scheme leaves every role
//! on the terminal's own default foreground and background, not on a private palette.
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

#[derive(Clone, Debug, Default)]
pub struct Theme {
    pub background: Option<Color>,
    pub surface: Option<Color>,
    pub surface_2: Option<Color>,
    pub code_bg: Option<Color>,
    pub hairline: Option<Color>,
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
        let Some(server) = server.filter(|theme| !theme.vars.is_empty()) else { return Theme::default() };
        let colour = |name: &str| server.vars.get(name).and_then(|value| hex(value));
        Theme {
            background: colour("--bg"),
            surface: colour("--surface"),
            surface_2: colour("--surface-2"),
            code_bg: colour("--code-bg"),
            hairline: colour("--hairline"),
            text: colour("--text"),
            muted: colour("--muted-text").or_else(|| colour("--muted")),
            accent: colour("--accent"),
            ok: colour("--ok"),
            danger: colour("--danger"),
            warn: colour("--warn"),
            thinking: colour("--thinking").or_else(|| colour("--accent")),
            link: colour("--link"),
            orange: colour("--orange"),
            rare: colour("--rare").or_else(|| colour("--accent")),
        }
    }

    pub fn colour(&self, role: Role) -> Option<Color> {
        match role {
            Role::Text | Role::SurfaceText | Role::RaisedText | Role::InlineCode => self.text,
            Role::Muted | Role::SurfaceMuted | Role::RaisedMuted => self.muted.or(self.text),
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
            Role::SurfaceBorder | Role::RaisedBorder => self.hairline(),
        }
    }

    /// Filled roles let the existing one-line renderer paint a card without knowing the frame.
    pub fn surface_for(&self, role: Role) -> Option<Color> {
        match role {
            Role::SurfaceText | Role::SurfaceMuted | Role::SurfaceBorder => Some(self.surface.unwrap_or_else(|| self.fallback_surface(false))),
            Role::RaisedText | Role::RaisedMuted | Role::RaisedBorder => Some(self.surface_2.unwrap_or_else(|| self.fallback_surface(true))),
            Role::InlineCode => self.code_bg.or_else(|| mix(self.surface_2.or(self.surface), self.background, 0.45)),
            _ => None,
        }
    }

    /// Derive a subtle fill only when the server did not provide its computed token.
    fn fallback_surface(&self, raised: bool) -> Color {
        mix(self.text, self.background, if raised { 0.06 } else { 0.025 }).unwrap_or(Color::Reset)
    }

    pub fn hairline(&self) -> Option<Color> { self.hairline.or_else(|| mix(self.text, self.background, 0.13)) }
}

/// Mix one supplied theme token into another, as the web's colour-mix rules do.
pub fn mix(from: Option<Color>, into: Option<Color>, share: f64) -> Option<Color> {
    let (Color::Rgb(r1, g1, b1), Color::Rgb(r2, g2, b2)) = (from?, into?) else { return None };
    let blend = |a: u8, b: u8| (a as f64 * share + b as f64 * (1.0 - share)).round() as u8;
    Some(Color::Rgb(blend(r1, r2), blend(g1, g2), blend(b1, b2)))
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
    fn server_tokens_win_without_inventing_defaults() {
        let server = ServerTheme {
            vars: [("--bg".into(), "#010203".into()), ("--accent".into(), "#abcdef".into())].into(),
            ..ServerTheme::default()
        };
        let theme = Theme::from_server(Some(&server));
        assert_eq!(theme.background, Some(Color::Rgb(1, 2, 3)));
        assert_eq!(theme.colour(Role::Accent), Some(Color::Rgb(0xab, 0xcd, 0xef)));
        assert_eq!(theme.text, None);
        assert_eq!(theme.colour(Role::Danger), None);
        assert_eq!(hex("#12xy00"), None);
        assert_eq!(hex("red"), None);
        assert_eq!(theme.surface_for(Role::SurfaceText), Some(Color::Reset));
        assert_eq!(theme.surface_for(Role::Text), None);
    }
}
