//! The Settings dialog (`SettingsDialog.tsx`, `settings.css`): a room nearly the window (up to 1100 x 720 here), a header with
//! the name and a close button, a 240 px rail of sections whose open face glides between rows on the spring, one centred
//! column per section (its name at 17 px over a 12 px-radius card of 64 px rows), and one Save bar under both.
//!
//! A row is the setting's name (14 / 500) and its hint (12.5, muted) on the left and its control on the right: a switch, a
//! segmented choice, or a plain value. The window's own settings (colour scheme, reduced motion) act at once; the rest are
//! shown for the layout and keep their values for the window's life until the sections are wired to `/api/settings`.

use rune::{Color, El, ScrollSpec, TextStyle, Transition, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Switch};

use crate::icons::Glyph;
use crate::theme::{self, Theme};
use crate::ui::{hairline, icon, icon_button, icons};
use crate::State;

const RAIL_W: f32 = 240.0;
const ITEM_H: f32 = 36.0;
const ITEM_GAP: f32 = 2.0;
const ROW_H: f32 = 64.0;

/// Sections in the rail's order: key, label, glyph.
const SECTIONS: &[(&str, &str, Glyph)] = &[
    ("device", "This device", icons::SCREEN),
    ("look", "Appearance", icons::PALETTE),
    ("agents", "Agents", icons::AGENTS),
    ("tools", "Tool cards", icons::TOOL),
    ("network", "Network and sign-in", icons::GLOBE),
    ("access", "Folders and access", icons::FOLDER),
];

/// What the dialog keeps: whether it is open, the section, and each switch by its index in `FLAGS`.
#[derive(Clone, Debug)]
pub struct SettingsState {
    pub open: bool,
    pub section: usize,
    pub flags: [bool; 12],
    /// The Save bar's answer: set when Save is pressed, cleared by the next change.
    pub saved: bool,
    pub light: bool,
    /// The harnesses the server reports (name, found or not, and the line under it); `None` until read or with no server.
    pub agents: Option<Vec<AgentLine>>,
}

/// One harness as the Agents section lists it: the server's own words for where it was found.
#[derive(Clone, Debug)]
pub struct AgentLine {
    pub name: String,
    pub enabled: bool,
    pub detail: String,
}

impl AgentLine {
    pub fn from_status(h: &awui_api::HarnessStatus) -> Self {
        let detail = if h.available {
            match (&h.version, &h.base_id) {
                (Some(v), _) => format!("{} · {v}", h.id),
                (None, Some(base)) => format!("{} · an instance of {base}", h.id),
                (None, None) => format!("{} · found", h.id),
            }
        } else {
            format!("{} · {}", h.id, h.reason.as_deref().unwrap_or("not installed"))
        };
        AgentLine { name: h.display_name.clone(), enabled: h.enabled.unwrap_or(h.available) && h.available, detail }
    }
}

impl Default for SettingsState {
    fn default() -> Self {
        SettingsState { open: false, section: 0, flags: [true, true, false, true, true, true, false, true, true, true, false, false], saved: false, light: false, agents: None }
    }
}

/// One setting: its flag slot, label and hint.
struct Flag(usize, &'static str, &'static str);

const DEVICE: &[Flag] = &[
    Flag(0, "Completion chime", "Play a short sound when a run finishes or needs you."),
    Flag(1, "Desktop notifications", "Tell the system when a chat needs an answer."),
    Flag(2, "Keep the window awake", "Stop the display sleeping while a run is going."),
];

const AGENTS: &[(usize, &str, &str)] = &[
    (3, "Pi", "pi · found on PATH"),
    (4, "omp", "omp · found on PATH"),
    (5, "Claude Code", "claude · signed in"),
    (6, "Codex", "codex · not installed"),
    (7, "OpenCode", "opencode · found on PATH"),
    (8, "Hermes", "hermes · found on PATH"),
    (9, "Grok Build", "grok · found on PATH"),
    (10, "DeepSeek Harness", "dsh · not installed"),
];

fn flip(s: &mut State, slot: usize) {
    s.settings.flags[slot] = !s.settings.flags[slot];
    s.settings.saved = false;
}

/// A row: name and hint at the start, the control at the end, a hairline under all but the last.
fn setting_row(t: &Theme, key: String, label: &str, hint: &str, control: El, last: bool) -> El {
    let mut r = row()
        .key(key)
        .w_full()
        .min_h(ROW_H)
        .px(16.0)
        .py(10.0)
        .gap(16.0)
        .center_y()
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(text(label.to_string()).font(TextStyle::new(14.0, 500.0).lh(20.0)).color(t.text))
                .child(text(hint.to_string()).font(TextStyle::new(12.5, 400.0).lh(17.0)).color(t.muted).wrap()),
        )
        .child(control);
    if !last {
        r = r.child(el().w_full().absolute(0.0, ROW_H - 1.0).h(1.0).fill(t.hairline()));
    }
    r
}

fn switch(s: &State, slot: usize, label: &str) -> El {
    Switch::new(s.settings.flags[slot]).label(label.to_string()).hide_label().web().control_size(ControlSize::Regular).on_toggle(move |s: &mut State| flip(s, slot)).build(&s.kit)
}

/// A choice as joined pills: the chosen one on the raised face.
pub(crate) fn segmented(t: &Theme, key: &str, options: &[&str], chosen: usize, on_pick: impl Fn(&mut State, usize) + Clone + 'static) -> El {
    let mut group = row().key(key.to_string()).h(32.0).padding(2.0).gap(2.0).radius(10.0).fill(t.hover());
    for (i, name) in options.iter().enumerate() {
        let pick = on_pick.clone();
        let mut b = el()
            .key(format!("{key}-{i}"))
            .role("button")
            .label(name.to_string())
            .focusable(true)
            .h(28.0)
            .px(12.0)
            .radius(8.0)
            .center()
            .on_press(move |s: &mut State| pick(s, i))
            .child(text(name.to_string()).font(theme::body_medium_13()).color(if i == chosen { t.text } else { t.muted }));
        if i == chosen {
            b = b.fill(t.raised()).border(1.0, t.hairline());
        } else {
            b = b.hover(t.hover());
        }
        group = group.child(b);
    }
    group
}

fn value(t: &Theme, v: &str) -> El {
    text(v.to_string()).font(theme::mono_small()).color(t.text_2)
}

/// The section's card: its rows over one face with a 12 px radius and a hairline.
pub(crate) fn card(t: &Theme, rows: Vec<El>) -> El {
    let mut c = col().w_full().radius(12.0).clip_rounded(12.0).fill(crate::context_ui::face(t)).border(1.0, t.hairline());
    for r in rows {
        c = c.child(r);
    }
    c
}

fn section(s: &State) -> El {
    let t = &s.theme;
    let (key, name, _) = SECTIONS[s.settings.section.min(SECTIONS.len() - 1)];
    let rows: Vec<El> = match key {
        "device" => DEVICE.iter().enumerate().map(|(i, f)| setting_row(t, format!("row-{}", f.0), f.1, f.2, switch(s, f.0, f.1), i + 1 == DEVICE.len())).collect(),
        "look" => vec![
            setting_row(
                t,
                "scheme".into(),
                "Colour scheme",
                "Light or dark for this window. A server scheme in config.yml wins when you start with --live.",
                segmented(t, "scheme-pick", &["Light", "Dark"], if s.settings.light { 0 } else { 1 }, |s, i| {
                    s.settings.light = i == 0;
                    s.settings.saved = false;
                    s.set_scheme(i == 0);
                }),
                false,
            ),
            setting_row(
                t,
                "motion".into(),
                "Reduce motion",
                "Springs and folds become short fades. Also follows the system setting.",
                Switch::new(s.reduced).label("Reduce motion").hide_label().web().control_size(ControlSize::Regular).on_toggle(|s: &mut State| s.reduced = !s.reduced).build(&s.kit),
                false,
            ),
            setting_row(t, "density".into(), "Density", "How much air the sidebar and the tool rows keep.", segmented(t, "density-pick", &["Comfortable", "Compact"], 0, |_s, _i| {}), true),
        ],
        "agents" if s.settings.agents.is_some() => {
            let list = s.settings.agents.as_deref().unwrap_or(&[]);
            list.iter()
                .enumerate()
                .map(|(i, a)| {
                    let control = Switch::new(a.enabled).label(a.name.clone()).hide_label().web().control_size(ControlSize::Regular).on_toggle(move |s: &mut State| {
                        if let Some(a) = s.settings.agents.as_mut().and_then(|l| l.get_mut(i)) {
                            a.enabled = !a.enabled;
                            s.settings.saved = false;
                        }
                    });
                    setting_row(t, format!("agent-live-{i}"), &a.name, &a.detail, control.build(&s.kit), i + 1 == list.len())
                })
                .collect()
        }
        "agents" => AGENTS.iter().enumerate().map(|(i, (slot, label, hint))| setting_row(t, format!("agent-{slot}"), label, hint, switch(s, *slot, label), i + 1 == AGENTS.len())).collect(),
        "tools" => vec![
            setting_row(t, "normalizer".into(), "Tool-card decisions", "Ask a small model to name what a command's output means. Off by default; spends a little.", switch(s, 11, "Tool-card decisions"), true),
        ],
        "network" => vec![
            setting_row(t, "host".into(), "Listening on", "Local only unless you sign in from elsewhere.", value(t, "127.0.0.1:4783"), false),
            setting_row(t, "remote".into(), "Remote sign-in", "A password for other devices, over your own network.", value(t, "Off"), true),
        ],
        _ => vec![
            setting_row(t, "roots".into(), "Workspace roots", "The folders a chat may open.", value(t, "~/projects"), false),
            setting_row(t, "state".into(), "State folder", "Where awui keeps its own notes, never your sessions.", value(t, "~/.local/state/awui"), true),
        ],
    };
    col()
        .key("settings-section")
        .w_full()
        .max_w(880.0)
        .gap(14.0)
        .child(text(name.to_string()).font(TextStyle::new(17.0, 600.0).lh(24.0)).color(t.text))
        .child(card(t, rows))
}

fn rail(s: &State) -> El {
    let t = &s.theme;
    let at = s.settings.section.min(SECTIONS.len() - 1);
    let mut list = col().key("settings-rail-list").w_full().gap(ITEM_GAP);
    // The open section's face is one element that glides to its row (the web's SlidingIndicator): raised under a hairline.
    list = list.child(
        el()
            .key("settings-face")
            .absolute(0.0, 0.0)
            .w_full()
            .h(ITEM_H)
            .radius(8.0)
            .fill(t.raised())
            .border(1.0, t.hairline())
            .offset(0.0, at as f32 * (ITEM_H + ITEM_GAP))
            .motion(theme::SPRING),
    );
    for (i, (key, label, glyph)) in SECTIONS.iter().enumerate() {
        let on = i == at;
        list = list.child(
            row()
                .key(format!("section-{key}"))
                .role("tab")
                .label(label.to_string())
                .focusable(true)
                .w_full()
                .h(ITEM_H)
                .px(12.0)
                .gap(8.0)
                .radius(8.0)
                .center_y()
                .hover(if on { Color::p3(0.0, 0.0, 0.0).alpha(0.0) } else { t.hover() })
                .on_press(move |s: &mut State| s.settings.section = i)
                .child(icon("g", *glyph, 14.0, if on { t.text } else { t.muted }))
                .child(text(label.to_string()).font(theme::body_medium_13()).color(if on { t.text } else { t.text_2 })),
        );
    }
    col()
        .key("settings-rail")
        .w(RAIL_W)
        .h_full()
        .px(12.0)
        .py(16.0)
        .gap(12.0)
        .child(
            row()
                .key("settings-search")
                .w_full()
                .h(34.0)
                .px(10.0)
                .gap(8.0)
                .radius(10.0)
                .center_y()
                .fill(t.hover())
                .child(icon("g", icons::SEARCH, 14.0, t.muted))
                .child(text("Search settings").font(theme::small()).color(t.muted)),
        )
        .child(list)
}

fn save_bar(s: &State) -> El {
    let t = &s.theme;
    let saved = s.settings.saved;
    row()
        .key("settings-save")
        .w_full()
        .h(60.0)
        .px(20.0)
        .gap(12.0)
        .center_y()
        .child(text(if saved { "All changes saved." } else { "Changes apply when you save." }).font(theme::small()).color(if saved { t.ok } else { t.muted }))
        .child(el().grow(1.0))
        .child(
            Button::new(if saved { "Saved" } else { "Save" })
                .variant(ButtonVariant::Contrast)
                .on_press(|s: &mut State| s.settings.saved = true)
                .build(&s.kit)
                .key("save-button"),
        )
}

/// The overlay: the dim, and the room over it.
pub fn dialog(s: &State, window: (f32, f32)) -> El {
    let t = &s.theme;
    let w = (window.0 - 64.0).clamp(560.0, 1100.0);
    let h = (window.1 - 64.0).clamp(420.0, 720.0);
    let head = row()
        .key("settings-head")
        .w_full()
        .h(56.0)
        .px(20.0)
        .center_y()
        .child(text("Settings").font(theme::title()).color(t.text))
        .child(el().grow(1.0))
        .child(icon_button("settings-close", icons::X, "Close settings", t.muted, t).on_press(|s: &mut State| s.settings.open = false));
    let pane = col()
        .key("settings-pane")
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .scroll(ScrollSpec { stick_bottom: false })
        .child(col().w_full().px(28.0).py(24.0).child(section(s)));
    let body = row()
        .key("settings-body")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(rail(s))
        .child(el().w(1.0).h_full().fill(t.hairline()))
        .child(pane);
    let room = col()
        .key("settings-room")
        .w(w)
        .h(h)
        .radius(16.0)
        .clip_rounded(16.0)
        .fill(t.card())
        .border(1.0, t.hairline_strong())
        .shadow(16.0, 48.0, Color::p3(0.0, 0.0, 0.0).alpha(0.45))
        .on_escape(|s: &mut State, _tx: &mut rune::Tx| s.settings.open = false)
        .transition(Transition::opacity())
        .transition_motion(theme::SPRING_ANIM, theme::LEAVE)
        .child(head)
        .child(hairline(t))
        .child(body)
        .child(hairline(t))
        .child(save_bar(s));
    col()
        .key("settings-scrim")
        .absolute(0.0, 0.0)
        .w(window.0)
        .h(window.1)
        .center()
        .fill(Color::p3(0.0, 0.0, 0.0).alpha(0.30))
        .on_press(|s: &mut State| s.settings.open = false)
        .child(room)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(json: serde_json::Value) -> awui_api::HarnessStatus {
        let mut base = serde_json::json!({ "id": "pi", "displayName": "Pi", "available": true, "capabilities": {}, "accent": "#fff" });
        base.as_object_mut().unwrap().extend(json.as_object().unwrap().clone());
        serde_json::from_value(base).expect("a harness status")
    }

    #[test]
    fn an_agent_line_says_where_the_server_found_it() {
        let found = AgentLine::from_status(&status(serde_json::json!({ "version": "1.2.3" })));
        assert_eq!((found.name.as_str(), found.enabled, found.detail.as_str()), ("Pi", true, "pi · 1.2.3"));
        let missing = AgentLine::from_status(&status(serde_json::json!({ "available": false, "reason": "pi is not on PATH" })));
        assert!(!missing.enabled);
        assert_eq!(missing.detail, "pi · pi is not on PATH");
    }
}
