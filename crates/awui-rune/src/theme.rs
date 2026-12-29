//! The awui dark theme as Rune values.
//!
//! The colours are awui's own dark tokens (`src/web/styles/tokens.css`), and the springs are its
//! motion tokens (`src/web/styles/motion.css`): one damped oscillator, 0.38 s, damping 0.72, so
//! `Spring::new(0.38, 0.28)` (Rune takes SwiftUI's `bounce`, where 1 - bounce is the damping
//! fraction). `PRESS` is the harder-damped press spring (2.8 % overshoot, settles by 62 %), and
//! `EASE_OUT` is awui's `cubic-bezier(0.16, 1, 0.3, 1)` for what streams in and never springs.

use rune::color::hex;
use rune::{Color, Curve, Easing, Spring, TextStyle, Transition};
use rune_motion::{Edge, Effect, Reveal, Vec2};

/// awui's `--spring` as the browser runs it: the sampled `linear()` stops of
/// `styles/motion.css`, pasted verbatim into a 0.38 s tween. This is the exact curve, and like
/// a CSS transition it restarts on a retarget rather than keeping velocity.
pub static SPRING_STOPS: [[f32; 2]; 16] = [
    [0.0, 0.0],
    [0.052, 0.261],
    [0.088, 0.424],
    [0.122, 0.569],
    [0.158, 0.693],
    [0.192, 0.796],
    [0.23, 0.882],
    [0.268, 0.948],
    [0.308, 0.996],
    [0.34, 1.023],
    [0.372, 1.041],
    [0.41, 1.051],
    [0.452, 1.055],
    [0.517, 1.049],
    [0.768, 1.008],
    [1.0, 1.0],
];

/// The same curve the browser runs: `--spring` over `--dur-spring` (0.38 s).
pub const SPRING_CURVE: Curve = Curve::tween(0.38, Easing::Piecewise(&SPRING_STOPS));

/// A fold's spring is the web's open spring: 0.38 s, bounce 0.3 (`--spring`, a slight
/// over-turn and a few pixels of give), quicker than the panel edge's full curve.
pub const FOLD_SPRING: Spring = Spring::new(0.30, 0.30);
/// A fold shuts on the web's close: `SHUT_MS`'s 260 ms ease-out with a few pixels of give
/// (Collapse.tsx's shut keyframes land at 72 % and bounce once), then still.
pub const FOLD_CLOSE: Spring = Spring::new(0.26, 0.20);
/// Every fold's chevron turn (`.fold-chevron`): `--spring` over `--dur-open` both ways, a CSS
/// transition, so a reversal mid-turn starts back from where it is over the share it has come.
pub const FOLD_TURN: rune::Anim = Curve::tween_proportional(0.38, Easing::Piecewise(&SPRING_STOPS));
/// A pill trigger's chevron (`.pill-trigger > .icon:last-child`: the composer's and start screen's chips): it turns
/// over 150 ms on `--ease-out` both ways, never on the fold spring.
pub const PILL_TURN: Curve = Curve::tween(0.15, EASE_OUT);
/// The same oscillator as a physics spring, for layout edges that must retarget with velocity.
///
/// awui's token is damping 0.72 sampled with an initial-velocity kick, so a plain
/// `Spring::new(0.38, 0.28)` would be 1.6x too slow: Rune's duration is the perceptual
/// 2*pi/omega, not the CSS timeline length. Fitted to awui's own numbers (the mark at 31 % of
/// 0.38 s, 5.5 % past it at 45 %), this reaches the mark at 0.118 s and peaks at 1.04.
/// `omega` and `zeta` in one place so the fitted spring stays a `const`.
pub const SPRING: Spring = Spring::new(core::f32::consts::TAU / 28.95, 0.28);
/// `--spring-press`: damping 0.82, the mark at 32 % of 0.22 s, settling by 62 %.
pub const PRESS: Spring = Spring::new(core::f32::consts::TAU / 62.9, 0.18);
/// `--spring-press`'s own `linear()` stops (motion.css): the give a press runs over `--dur-press`.
pub static SPRING_PRESS_STOPS: [[f32; 2]; 15] = [
    [0.0, 0.0], [0.04, 0.34], [0.07, 0.55], [0.10, 0.71], [0.13, 0.83], [0.16, 0.91], [0.19, 0.97], [0.225, 1.005],
    [0.26, 1.02], [0.29, 1.028], [0.32, 1.028], [0.37, 1.024], [0.45, 1.012], [0.62, 1.0], [1.0, 1.0],
];
/// A press goes down on `--spring-press` over `--dur-press` (0.22 s) and comes back on `--spring` (0.38 s): the `:active` rule's
/// transition, then the control's own.
pub const PRESS_DOWN: Curve = Curve::tween(0.22, Easing::Piecewise(&SPRING_PRESS_STOPS));
pub const PRESS_UP: Curve = SPRING_CURVE;
/// `--pill-press`: how far a pressed button, pill or chip gives.
pub const PILL_PRESS: f32 = 0.96;
/// `.theme-card-pick`: the slight give a whole tile or another large pressable surface takes. Full-width rows and tabs stay still on the web, not this.
pub const TILE_PRESS: f32 = 0.985;
/// `--dur-hover` on CSS `ease`: a hover wash fades in and out.
pub const HOVER: Curve = Curve::tween(0.12, Easing::EASE);
/// What streams in during a run stays eased out, never sprung.
pub const EASE_OUT: Easing = Easing::cubic(0.16, 1.0, 0.3, 1.0);

/// Persistent marks' paint sample cap (`--indicator-fps`, 30 Hz).
pub const INDICATOR_FPS: f32 = 30.0;

/// One orbit of the Stop button's working arc (`--orbit-period`).
pub const ORBIT_PERIOD: f64 = 2.4;

/// One-shot task completion: check in 0.18 s, strike across in 0.22 s on --ease-out.
pub const COMPLETION_CHECK: f64 = 0.18;
pub const COMPLETION_STRIKE: f64 = 0.22;

/// The composer's focus pulse (motion.css's `--dur-focus-pulse`): the card's ring expands and
/// settles back on the web's 0.38 s spring stops over 0.46 s when the box takes focus from outside
/// the card, and how far the ring's spread runs past its resting 2 px (`--focus-pulse-grow`).
pub const FOCUS_PULSE_SECONDS: f64 = 0.46;
pub const FOCUS_PULSE_GROW: f32 = 6.0;

/// The working clock: one slow swell for everything that says "running" (`--dur-pulse`).
pub const PULSE_SECONDS: f64 = 2.6;

/// How a mouse wheel's notch glides. Rune's default is Chromium's ease-in-out: it hardly moves for its first 30 ms, and
/// stands still between slow notches. This moves at once and is still moving when the next notch comes.
pub const WHEEL_CURVE: rune::WheelCurve = rune::WheelCurve::Spring(Spring::new(0.35, 0.0));

/// The 0.38 s spring as an animation handle (a transition's enter or exit).
pub const SPRING_ANIM: Curve = SPRING_CURVE;
/// The first prompt's lift out of the start card: the same spring stops over the web's
/// 460 ms bubble land (`Conversation.tsx`'s `land` for `start-prompt:`), a touch slower
/// than the card's own 0.38 s so the words gather their bubble as they travel.
pub const SEND_CURVE: Curve = Curve::tween(0.46, Easing::Piecewise(&SPRING_STOPS));

/// What arrives while a run streams: 180 ms eased out (`--dur-enter`).
pub const ENTER: Curve = Curve::tween(0.18, EASE_OUT);
/// Leaving is quick and never sprung: `--dur-hover` on `--ease-out`, the curve every web exit
/// (`pop-*-leave`, `dialog-out`, `pane-out`, `rise-leave`) runs. The web holds the node a little
/// longer (`LEAVE_MS`, 160 ms) only so the unmount never cuts the last frame.
pub const LEAVE: Curve = Curve::tween(0.12, EASE_OUT);
/// The jump arrow's `sink-out`: the same 0.12 s, on CSS `ease-in`, so it gathers speed as it drops.
pub const SINK: Curve = Curve::tween(0.12, Easing::EASE_IN);
/// `settle-in` as the composer's chips run it (`.composer-paste`, `.composer-image`): 10 px up and from 0.97 scale
/// while fading in, over 0.24 s on `--ease-out`; the web unmounts a removed chip at once.
pub fn settle_in() -> Transition {
    Transition::asymmetric(Transition::offset(0.0, 10.0).combined(Transition::scale(0.97)).combined(Transition::opacity()), Transition::opacity())
}
pub const SETTLE_IN: Curve = Curve::tween(0.24, EASE_OUT);

/// `.limit-recovery`'s `rise-in`: 0.2 s on cubic-bezier(0.2, 0.8, 0.2, 1).
pub const LIMIT_IN: Curve = Curve::tween(0.2, Easing::cubic(0.2, 0.8, 0.2, 1.0));

/// `approval-fold-away`: the answered card's folded line fades out over 0.3 s on `--ease-out`.
pub const FOLD_AWAY: Curve = Curve::tween(0.3, EASE_OUT);

/// `tab-in`: a new session tab's rise and fade, 0.2 s on `--ease-out`.
pub const TAB_IN: Curve = Curve::tween(0.2, EASE_OUT);
/// A modal's scrim dims in over 0.22 s on CSS `ease` (`scrim-in`) and out on the quick clock on CSS
/// `ease-out` (`scrim-out`).
pub const SCRIM_IN: Curve = Curve::tween(0.22, Easing::EASE);
pub const SCRIM_OUT: Curve = Curve::tween(0.12, Easing::EASE_OUT);

/// A popover that opens downward (`menu-list`, the header and sidebar menus: `pop-down`): a clip
/// uncovers it from its top edge, the one at its anchor, while it settles the last 6 px down into
/// place and fades in. Never a scale: the web keeps the text sharp while it moves. It leaves the
/// same way back (`pop-down-leave`).
pub fn pop_down() -> Transition {
    pop(Edge::Top, -6.0)
}

/// A popover that opens upward from the composer (`pop-up`): uncovered from its bottom edge,
/// settling the last 6 px up.
pub fn pop_up() -> Transition {
    pop(Edge::Bottom, 6.0)
}

fn pop(edge: Edge, dy: f32) -> Transition {
    // A hard edge, as the web's `clip-path: inset(...)`: the content is uncovered, not faded in under a ramp.
    let clip = Effect { reveal: Some(Reveal { edge, feather: 0.0 }), ..Effect::IDENTITY };
    let e = Effect { offset: Vec2::new(0.0, dy), opacity: 0.0, ..clip };
    Transition { insertion: e, removal: e, ..Transition::opacity() }
}

/// A composer picker's glide (`model-morph.ts`'s `usePopupMorph`: the model, agent, effort and permission
/// menus, and the start screen's): it opens from 8 px toward its chip at 0.96 opacity over 190 ms, and leaves
/// back toward the chip and out over 140 ms, both on `cubic-bezier(.2, 0, 0, 1)`, never clipped or scaled.
/// `dy` is the travel toward the chip: +8 for a menu standing above it.
pub fn picker(dy: f32) -> Transition {
    Transition {
        insertion: Effect { offset: Vec2::new(0.0, dy), opacity: 0.96, ..Effect::IDENTITY },
        removal: Effect { offset: Vec2::new(0.0, dy), opacity: 0.0, ..Effect::IDENTITY },
        ..Transition::opacity()
    }
}
/// `usePopupMorph`'s clocks.
pub const PICK_IN: Curve = Curve::tween(0.19, Easing::cubic(0.2, 0.0, 0.0, 1.0));
pub const PICK_OUT: Curve = Curve::tween(0.14, Easing::cubic(0.2, 0.0, 0.0, 1.0));

/// A dialog (`dialog-in` / `dialog-out`): it rises 18 px into place as it fades in on the spring, and
/// drops 8 px as it fades out on the quick exit. Never a scale.
pub fn dialog() -> Transition {
    Transition::asymmetric(
        Transition::offset(0.0, 18.0).combined(Transition::opacity()),
        Transition::offset(0.0, 8.0).combined(Transition::opacity()),
    )
}

/// A phone's sheet (`rise-in` / `rise-leave`): up 8 px as it fades in, back down as it leaves.
pub fn rise() -> Transition {
    Transition::offset(0.0, 8.0).combined(Transition::opacity())
}

/// A dialog under 820 px (responsive.css's `.dialog[open]`): it rises 8 px in (`rise-in`) and still leaves on `dialog-out`.
pub fn phone_dialog() -> Transition {
    rise()
}

macro_rules! tokens {
    ($($name:ident: $hex:literal / $light:literal,)*) => {
        /// awui's dark palette, decoded once at startup. It is the whole documented token
        /// table; a screen uses a subset, so some fields are unread here.
        #[derive(Clone, Copy, Debug)]
        #[allow(dead_code)]
        pub struct Theme {
            $(pub $name: Color,)*
            /// `--raise-mix`: how much of the text colour lifts a raised surface (0 light, 0.16 dark).
            pub raise_mix: f32,
            /// `--hairline-mix`: how much of the text colour a hairline takes (22% light, 13% dark).
            pub hairline_mix: f32,
            /// How far `--card` mixes toward `--bg` (24% light so surface keeps 76%, 38% dark so it keeps 62%).
            pub card_mix: f32,
            /// Whether this is the light polarity (controls the glass specular and hairline steps).
            pub light: bool,
        }

        impl Theme {
            /// awui's dark scheme (`:root[data-theme="dark"]`).
            pub fn dark() -> Theme {
                Theme { $($name: hex_or($hex),)* raise_mix: 0.16, hairline_mix: 0.13, card_mix: 0.38, light: false }
            }

            /// awui's light scheme (the `:root` base of `tokens.css`).
            pub fn light() -> Theme {
                Theme { $($name: hex_or($light),)* raise_mix: 0.0, hairline_mix: 0.22, card_mix: 0.24, light: true }
            }
        }
    };
}

tokens! {
    bg: "#0e1014" / "#f2f3f6",
    surface: "#171a20" / "#ffffff",
    surface_2: "#22262e" / "#e8ecf1",
    border: "#313137" / "#cfd6df",
    control_border: "#67707a" / "#8a9099",
    text: "#f5f6f7" / "#0f1115",
    text_2: "#cfd3d6" / "#43454a",
    muted: "#979da6" / "#61666b",
    accent: "#7aaaff" / "#4176e6",
    accent_fg: "#0f1115" / "#ffffff",
    accent_hover: "#a3c4ff" / "#2f5fcc",
    link: "#8ab6ff" / "#2f5fcc",
    danger: "#f87171" / "#c81e1e",
    danger_hover: "#fca5a5" / "#a51818",
    warn: "#f7ad31" / "#b45309",
    ok: "#4ed17e" / "#15803d",
    ok_hover: "#86efac" / "#116432",
    info: "#5ccfe6" / "#0e7490",
    thinking: "#b69cff" / "#6d4fc2",
    orange: "#fb923c" / "#c2410c",
    selection: "#34415b" / "#dbe7fd",
    inverse_bg: "#f5f6f7" / "#141416",
    inverse_fg: "#141416" / "#f5f6f7",
}

/// A `#rrggbb` string as a colour; the terminal's own SGR colours arrive this way.
pub fn hex_color(s: &str) -> Color {
    hex_or(s)
}

/// A token's sRGB hex, decoded. A malformed token is a programming error, so it panics loudly
/// rather than painting black.
fn hex_or(s: &str) -> Color {
    match hex(s) {
        Some(c) => c,
        None => panic!("theme token {s:?} is not a hex colour"),
    }
}

/// CSS `color-mix(in srgb, …)`: `t` of the way from `a` to `b` in gamma-encoded sRGB. Rune's own
/// `Color::mix` is in linear light, which lifts every dark mix (a raised surface came out twice as bright
/// as the web's), so every derived token mixes through this instead.
pub fn srgb_mix(a: Color, b: Color, t: f32) -> Color {
    let enc = |c: f32| if c <= 0.003_130_8 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 };
    let dec = |c: f32| if c <= 0.040_45 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
    let m = |x: f32, y: f32| dec(enc(x) + (enc(y) - enc(x)) * t);
    Color { r: m(a.r, b.r), g: m(a.g, b.g), b: m(a.b, b.b), a: a.a + (b.a - a.a) * t }
}

impl Theme {
    /// The built-in scheme for a polarity, then the server's own tokens laid over it. The server computed
    /// them with `buildThemeVars` (contrast-checked), so nothing here re-derives from a base16 palette; a
    /// token that is missing or not a `#rrggbb` hex keeps the built-in's value. No `vars` means the server
    /// has no scheme and the built-in stays as it is.
    pub fn with_server(self, server: &awui_client::ServerTheme) -> Theme {
        if server.vars.is_empty() {
            return self;
        }
        let mut t = match server.polarity.as_deref() {
            Some("light") => Theme::light(),
            Some("dark") => Theme::dark(),
            _ => self,
        };
        let pick = |name: &str, into: &mut Color| {
            if let Some(c) = server.vars.get(name).and_then(|v| hex(v)) {
                *into = c;
            }
        };
        pick("--bg", &mut t.bg);
        pick("--surface", &mut t.surface);
        pick("--surface-2", &mut t.surface_2);
        pick("--border", &mut t.border);
        pick("--control-border", &mut t.control_border);
        pick("--text", &mut t.text);
        pick("--text-2", &mut t.text_2);
        // `--muted-text` is the AA-checked one; `--muted` is for glyphs and sits at 3:1.
        pick("--muted-text", &mut t.muted);
        pick("--accent", &mut t.accent);
        pick("--accent-fg", &mut t.accent_fg);
        pick("--accent-hover", &mut t.accent_hover);
        pick("--link", &mut t.link);
        pick("--danger", &mut t.danger);
        pick("--danger-hover", &mut t.danger_hover);
        pick("--warn", &mut t.warn);
        pick("--ok", &mut t.ok);
        pick("--ok-hover", &mut t.ok_hover);
        pick("--info", &mut t.info);
        pick("--thinking", &mut t.thinking);
        pick("--orange", &mut t.orange);
        pick("--selection", &mut t.selection);
        pick("--inverse-bg", &mut t.inverse_bg);
        pick("--inverse-fg", &mut t.inverse_fg);
        t
    }

    /// Text that is dimmer than `muted`, for chrome that must not compete.
    pub fn faint(&self) -> Color {
        self.muted.alpha(0.72)
    }

    /// A hairline: awui mixes `--text` at 13 % (`--hairline-mix`).
    /// A hairline: awui mixes `--text` at `--hairline-mix` (13 % dark, 22 % light).
    pub fn hairline(&self) -> Color {
        self.text.alpha(self.hairline_mix)
    }

    /// A firmer edge: awui's `--hairline-strong` mixes `--text` at 21 %.
    /// A firmer edge: awui's `--hairline-strong` mixes `--text` 8 points above `--hairline-mix`.
    pub fn hairline_strong(&self) -> Color {
        self.text.alpha((self.hairline_mix + 0.08).min(1.0))
    }

    /// A row's hover wash (`--hover`: `--text` at 6 % over what is under it).
    pub fn hover(&self) -> Color {
        self.text.alpha(0.06)
    }

    /// A pressed or chosen row (`--active`: `--text` at 10 %).
    pub fn active(&self) -> Color {
        self.text.alpha(0.10)
    }

    /// An open header pane's icon (`header.css` `.chat-header .icon-btn.is-on`): `--text` at 12 %.
    /// Unlike `--active`, this is the header's own neutral fill, not the ordinary selection wash.
    pub fn header_tool_on(&self) -> Color {
        self.text.alpha(0.12)
    }

    /// An in-page card: 62 % of the surface over the page (`--card`).
    /// An in-page card: `--card-mix` of the surface over the page (62 % dark, 76 % light).
    pub fn card(&self) -> Color {
        srgb_mix(self.surface, self.bg, self.card_mix)
    }

    /// A code panel's fill (`--code-bg`: 45 % of `--surface-2` over the page).
    pub fn code_bg(&self) -> Color {
        srgb_mix(self.surface_2, self.bg, 0.55)
    }

    /// A user prompt's bubble (`--bubble`: the accent at 10 % over `--surface-2`).
    pub fn bubble(&self) -> Color {
        srgb_mix(self.surface_2, self.accent, 0.10)
    }

    /// The raised surface a card or a dock sits on (`--raised`: `--text` at 16 % over the surface).
    pub fn raised(&self) -> Color {
        srgb_mix(self.surface, self.text, self.raise_mix)
    }

    /// The top-edge specular of a glass surface (`--glass-specular`): white at 45 % light, 7 % dark.
    pub fn glass_rim_top(&self) -> Color {
        Color::WHITE.alpha(if self.light { 0.45 } else { 0.07 })
    }

    /// The leading-edge specular of a glass rim (`--glass-rim-lead`: 30 % of the top in light, 50 % dark).
    pub fn glass_rim_lead(&self) -> Color {
        let top = if self.light { 0.45 } else { 0.07 };
        Color::WHITE.alpha(top * if self.light { 0.30 } else { 0.50 })
    }

    /// The near layer of `--shadow-float` (black at 20 % light, 40 % dark).
    pub fn shadow_near(&self) -> Color {
        Color::p3(0.0, 0.0, 0.0).alpha(if self.light { 0.2 } else { 0.4 })
    }

    /// The far layer of `--shadow-float` (black at 28 % light, 56 % dark).
    pub fn shadow_far(&self) -> Color {
        Color::p3(0.0, 0.0, 0.0).alpha(if self.light { 0.28 } else { 0.56 })
    }

    /// The glass dock's face (`--dock-face`: 70 % of the raised surface over a card).
    pub fn dock(&self) -> Color {
        srgb_mix(self.raised(), self.card(), 0.3)
    }
}

/// The type ramp: awui's `--font-sans` sizes (Inter) and its mono stack (JetBrains Mono).
/// `--chat-font` is 14.5 on a 1.62 line, `--chat-small` 13, `--label-size` 11.5, `--chat-code` 12.5.
pub fn body() -> TextStyle {
    TextStyle::new(14.5, 400.0).lh(23.5)
}
pub fn body_medium() -> TextStyle {
    TextStyle::new(14.5, 500.0).lh(23.5)
}
/// A chat header's project crumb and title on one 20px line. These are web `header.css`, not a
/// session sidebar row's 14/18 metrics.
pub fn header_project() -> TextStyle {
    TextStyle::new(15.0, 400.0).lh(20.0)
}
pub fn header_title() -> TextStyle {
    TextStyle::new(15.0, 600.0).lh(20.0).tracking(-0.21)
}
/// The header's secondary facts (12 on a 20px line).
pub fn header_fact() -> TextStyle {
    TextStyle::new(12.0, 400.0).lh(20.0)
}
pub fn header_fact_medium() -> TextStyle {
    TextStyle::new(12.0, 500.0).lh(20.0)
}
pub fn header_project_phone() -> TextStyle {
    TextStyle::new(12.0, 400.0).lh(20.0)
}
/// A row's title: 14 / 500 on an 18px line, as the web's SessionRow measures it.
pub fn row_title() -> TextStyle {
    TextStyle::new(14.0, 500.0).lh(18.0)
}
/// The name of the chat being opened (`.switch-splash`'s 20/600 title).
pub fn splash_title() -> TextStyle {
    TextStyle::new(20.0, 600.0).lh(26.0).tracking(-0.2)
}
pub fn small() -> TextStyle {
    TextStyle::new(13.0, 400.0).lh(19.5)
}
/// A session row's second line (project and branch), one step lighter than the title.
pub fn subline() -> TextStyle {
    TextStyle::new(12.0, 400.0).lh(16.0)
}
/// The age or state word that ends that line: smaller than the subline and in figures that do not shift.
pub fn meta() -> TextStyle {
    TextStyle::new(11.5, 400.0).lh(16.0)
}
/// The state word ("Needs you"): the meta size at 500, the one word on the line that is not quiet.
pub fn meta_strong() -> TextStyle {
    TextStyle::new(11.5, 500.0).lh(16.0)
}
pub fn label() -> TextStyle {
    TextStyle::new(11.5, 500.0).lh(16.0)
}
/// How many a group holds, at the end of its head (the web's 12px, weight 400).
pub fn count() -> TextStyle {
    TextStyle::new(12.0, 400.0).lh(16.0)
}
/// The sidebar's own title and the chat header's session name.
pub fn title() -> TextStyle {
    TextStyle::new(14.0, 600.0).lh(20.0)
}
pub fn heading() -> TextStyle {
    // Web context headings settle on a 19.5px line box.
    TextStyle::new(13.0, 600.0).lh(19.5)
}
/// The Settings section's web `h3`: the 17 / 24 paper heading, below the dialog's own title.
pub fn section_heading() -> TextStyle {
    TextStyle::new(17.0, 600.0).lh(24.0)
}
pub fn mono() -> TextStyle {
    TextStyle::new(12.5, 400.0).lh(18.75).mono()
}
pub fn mono_small() -> TextStyle {
    TextStyle::new(11.0, 400.0).lh(16.5).mono()
}

/// A composer chip's label: 13 at the medium weight.
pub fn body_medium_13() -> TextStyle {
    TextStyle::new(13.0, 500.0).lh(18.0)
}
/// A composer pill trigger (the web's `.pill-trigger`): 13 at 500 on the 1.5 line.
pub fn pill_label() -> TextStyle {
    TextStyle::new(13.0, 500.0).lh(19.5)
}
/// A mono target in a call row (`.tool-target`: 12.5 at 550) and the quieter mono of what was only looked at.
pub fn mono_target() -> TextStyle {
    TextStyle::new(12.5, 550.0).lh(18.0).mono()
}
pub fn mono_small_plain() -> TextStyle {
    TextStyle::new(12.5, 400.0).lh(18.0).mono()
}
/// An MCP server's one-letter mark.
pub fn monogram() -> TextStyle {
    TextStyle::new(9.0, 700.0).lh(12.0)
}
/// A request's question: the web's `.approval-headline`, 15 at the semibold weight on a 1.35 line.
pub fn request_title() -> TextStyle {
    TextStyle::new(15.0, 600.0).lh(20.25)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every token decodes, and the page is the near-black awui paints.
    #[test]
    fn every_token_parses() {
        let t = Theme::dark();
        assert!(t.bg.luminance() < 0.01, "the page is near black");
        assert!(t.text.luminance() > 0.9 * t.bg.luminance() + 0.8, "text is light");
        assert_eq!(t.accent.a, 1.0);
    }

    /// The pasted curve is awui's: it reaches its mark at 30.8 % of 0.38 s, runs 5.5 % past it
    /// at 45.2 %, and is back on it by 76.8 %.
    #[test]
    fn the_pasted_curve_is_awuis() {
        let curve = Easing::Piecewise(&SPRING_STOPS);
        let mark = curve.eval(0.308);
        assert!((mark - 0.996).abs() < 0.003, "reaches its mark at 30.8 %: {mark}");
        let overshoot = curve.eval(0.452);
        assert!((overshoot - 1.055).abs() < 0.003, "+5.5 % at 45.2 %: {overshoot}");
        assert!((curve.eval(1.0) - 1.0).abs() < 1e-5, "lands exactly");
    }

    /// The fitted physics spring keeps awui's shape within a few percent, so a retargeting
    /// layout edge reads like the browser's curve.
    #[test]
    fn the_fitted_spring_reaches_the_mark_at_31_percent() {
        let at = |t: f32| SPRING.sample(0.0, 0.0, 1.0, t).0;
        let mark = at(0.38 * 0.31);
        assert!((mark - 1.0).abs() < 0.06, "reaches its mark near 31 %: {mark}");
        let peak = at(0.38 * 0.41);
        assert!(peak > 1.02 && peak < 1.07, "overshoots a little: {peak}");
        assert!((at(0.38 * 2.0) - 1.0).abs() < 0.01, "settles");
    }
}


#[cfg(test)]
mod server_tests {
    use super::*;

    fn mocha() -> awui_client::ServerTheme {
        let vars = [("--bg", "#1e1e2e"), ("--text", "#cdd6f4"), ("--accent", "#89b4fa"), ("--muted-text", "#9c9ea8"), ("--warn", "not-a-colour")];
        awui_client::ServerTheme {
            source: "file".into(),
            name: Some("Catppuccin Mocha".into()),
            polarity: Some("dark".into()),
            vars: vars.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
        }
    }

    #[test]
    fn a_scheme_replaces_the_tokens_it_names_and_keeps_the_rest() {
        let t = Theme::light().with_server(&mocha());
        assert_eq!(t.bg, hex("#1e1e2e").unwrap());
        assert_eq!(t.accent, hex("#89b4fa").unwrap());
        assert_eq!(t.muted, hex("#9c9ea8").unwrap());
        // Not named: the dark built-in (the scheme says dark), not the light base it was called on.
        assert_eq!(t.surface, Theme::dark().surface);
        // Not a hex: ignored, never a black or a panic.
        assert_eq!(t.warn, Theme::dark().warn);
        assert_eq!(t.raise_mix, 0.16);
    }

    #[test]
    fn no_scheme_leaves_the_built_in_alone() {
        let t = Theme::light().with_server(&awui_client::ServerTheme::default());
        assert_eq!(t.bg, Theme::light().bg);
    }

    #[test]
    fn scheme_derived_mixes_match_tokens_css() {
        let dark = Theme::dark();
        assert!((dark.hairline().a - 0.13).abs() < 1e-6, "dark hairline 13%");
        assert!((dark.hairline_strong().a - 0.21).abs() < 1e-6, "dark strong 21%");
        assert_eq!(dark.card(), srgb_mix(dark.surface, dark.bg, 0.38), "dark card 62% surface");
        let light = Theme::light();
        assert!((light.hairline().a - 0.22).abs() < 1e-6, "light hairline 22%");
        assert!((light.hairline_strong().a - 0.30).abs() < 1e-6, "light strong 30%");
        assert_eq!(light.card(), srgb_mix(light.surface, light.bg, 0.24), "light card 76% surface");
        assert!((dark.glass_rim_top().a - 0.07).abs() < 1e-6 && (dark.glass_rim_lead().a - 0.035).abs() < 1e-6, "dark glass rim 7%/3.5%");
        assert!((light.glass_rim_top().a - 0.45).abs() < 1e-6 && (light.glass_rim_lead().a - 0.135).abs() < 1e-6, "light glass rim 45%/13.5%");
    }

    #[test]
    fn base16_polarity_picks_the_scheme_mixes() {
        let light_scheme = awui_client::ServerTheme {
            source: "library".into(), polarity: Some("light".into()),
            vars: [("--bg", "#101010"), ("--surface", "#202020"), ("--text", "#eeeeee")].into_iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
            ..Default::default()
        };
        let light = Theme::dark().with_server(&light_scheme);
        assert_eq!(light.bg, hex("#101010").unwrap());
        assert!((light.hairline().a - 0.22).abs() < 1e-6, "a light base16 scheme keeps the light hairline");
        assert_eq!(light.card(), srgb_mix(light.surface, light.bg, 0.24), "a light base16 scheme keeps the 76% card");
        let dark_scheme = awui_client::ServerTheme {
            source: "library".into(), polarity: Some("dark".into()),
            vars: [("--bg", "#101010"), ("--surface", "#202020"), ("--text", "#eeeeee")].into_iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
            ..Default::default()
        };
        let dark = Theme::light().with_server(&dark_scheme);
        assert_eq!(dark.bg, hex("#101010").unwrap());
        assert!((dark.hairline().a - 0.13).abs() < 1e-6, "a dark base16 scheme keeps the dark hairline");
        assert_eq!(dark.card(), srgb_mix(dark.surface, dark.bg, 0.38), "a dark base16 scheme keeps the 62% card");
    }
}
