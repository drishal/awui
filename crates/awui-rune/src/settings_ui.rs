//! The Settings dialog (`SettingsDialog.tsx`, `settings.css`): a room nearly the window (up to 1100 x 720 here), a header with
//! the name and a close button, a 240 px rail of sections whose open face glides between rows on the spring, one centred
//! column per section (its name at 17 px over a 12 px-radius card of 64 px rows), and one Save bar under both.
//!
//! A row is the setting's name (14 / 500) and its hint (12.5, muted) on the left and its control on the right: a switch, a
//! segmented choice, or a plain value. The window's own settings (colour scheme, reduced motion) act at once. The server's
//! (agents, tool cards, listening address, folders) edit a `SettingsDraft` that Save sends through `PUT /api/settings` as only
//! the keys that changed; the server's refusal is shown in the Save bar and the draft stays as typed. A window with no server
//! draws a sample draft, and Save says there is nothing to save to.

use awui_view::settings::{SettingsDraft, SettingsView};
use awui_client::{ApiError, HarnessStatus, ServerSettings};
use rune::{Color, El, ScrollSpec, TextStyle, Transition, col, el, row, text};
use rune_kit::{Button, ButtonVariant};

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

/// What the dialog keeps: whether it is open, the section, the window's own switches by their index in `FLAGS`, and the
/// server's settings as a draft being edited.
#[derive(Clone, Debug)]
pub struct SettingsState {
    pub open: bool,
    pub section: usize,
    pub flags: [bool; 3],
    pub light: bool,
    /// The server's settings and the edits over them; `None` until read (or with no server, where the sample stands in).
    pub draft: Option<SettingsDraft>,
    /// A read that failed, shown in place of the server's sections.
    pub load_error: Option<String>,
    /// The Save bar's answer: set when a save lands, cleared by the next change.
    pub saved: bool,
    pub saving: bool,
    /// The server's refusal of the last save, in its own words.
    pub refusal: Option<String>,
    /// A saved setting that waits for a restart, in the Save bar's words.
    pub restart_note: Option<String>,
}

/// What a worker sends back: the first read of the server's settings, or the answer to a save.
pub enum SettingsMsg {
    Loaded(Result<SettingsDraft, String>),
    Saved(Result<ServerSettings, ApiError>),
}

impl Default for SettingsState {
    fn default() -> Self {
        SettingsState { open: false, section: 0, flags: [true, true, false], light: false, draft: None, load_error: None, saved: false, saving: false, refusal: None, restart_note: None }
    }
}

/// A server's settings and its harnesses as a window with no server shows them: the layout's sample, not a claim about this machine.
pub fn sample_draft() -> SettingsDraft {
    let statuses: Vec<HarnessStatus> = [
        ("pi", "Pi", true, Some("1.8.0")),
        ("omp", "omp", true, Some("14.2.1")),
        ("claude", "Claude Code", true, Some("2.1.0")),
        ("codex", "Codex", false, None),
        ("opencode", "OpenCode", true, Some("0.9.4")),
        ("hermes", "Hermes", true, Some("0.4.0")),
        ("grok", "Grok Build", true, Some("0.3.2")),
        ("dsh", "DeepSeek Harness", false, None),
    ]
    .iter()
    .map(|(id, name, available, version)| {
        serde_json::from_value(serde_json::json!({
            "id": id, "displayName": name, "available": available, "version": version,
            "reason": (!available).then_some("not installed"), "capabilities": {}, "accent": "#808080"
        }))
        .expect("a sample harness status")
    })
    .collect();
    let server: ServerSettings = serde_json::from_str(r#"{
        "editable": true, "writable": true, "canRestart": false, "restartPending": [], "envOverrides": [],
        "harnessDefaultOrder": ["pi", "omp", "claude", "codex", "opencode", "hermes", "grok", "dsh"],
        "values": {
            "port": 4783, "host": "127.0.0.1", "username": "", "hasPassword": false,
            "workspaceRoots": ["~/projects"], "allowedHosts": [], "allowedTailscaleUsers": [],
            "theme": null, "themeScheme": null, "textScale": null, "chatWidth": null, "density": "comfortable",
            "sidebarStyle": null, "toolStyle": null, "statusPlace": null, "font": null,
            "autocollapseSidebar": true, "showStatusBar": false, "herdr": true, "desktopBackground": true,
            "orchestrationEnabled": true, "orchestrationAllowedModels": [], "orchestrationDeniedModels": [],
            "harnessOrder": [], "harnessesOff": [], "harnessCheckMinutes": 0,
            "normalizerEnabled": false, "normalizerBackend": "local-clef-flash", "normalizerEndpoint": "",
            "normalizerJevBaseUrl": "", "normalizerJevModel": "", "normalizerCloudflareAccountId": "",
            "normalizerMinChoiceProbability": 0.7, "normalizerMinNoul": 0.7, "normalizerCache": true,
            "normalizerTimeoutMs": null, "normalizerAllowFreeText": false,
            "hasJevKey": false, "hasCommandCodeKey": false, "hasCloudflareToken": false
        }
    }"#)
    .expect("a sample settings document");
    SettingsDraft::from_responses(server, &statuses)
}

/// The draft as the sections draw it: the server's, or the sample.
fn view_of(s: &State) -> (SettingsView, bool) {
    match &s.settings.draft {
        Some(d) => (d.view(), true),
        None => (sample_draft().view(), false),
    }
}

/// Change the draft and clear the Save bar's last answer. With no draft (no server) a change has nowhere to go.
fn edit(s: &mut State, change: impl FnOnce(&mut SettingsDraft)) {
    if let Some(d) = s.settings.draft.as_mut() {
        change(d);
        s.settings.saved = false;
        s.settings.refusal = None;
        s.settings.restart_note = None;
    }
}

/// One setting: its flag slot, label and hint.
struct Flag(usize, &'static str, &'static str);

const DEVICE: &[Flag] = &[
    Flag(0, "Completion chime", "Play a short sound when a run finishes or needs you."),
    Flag(1, "Desktop notifications", "Tell the system when a chat needs an answer."),
    Flag(2, "Keep the window awake", "Stop the display sleeping while a run is going."),
];

fn flip(s: &mut State, slot: usize) {
    s.settings.flags[slot] = !s.settings.flags[slot];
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
    crate::controls::switch(s, format!("flag-{slot}"), s.settings.flags[slot], label, move |s: &mut State| flip(s, slot))
}

/// A choice as joined pills: the chosen one on the raised face.
pub(crate) fn segmented(t: &Theme, key: &str, options: &[&str], chosen: usize, on_pick: impl Fn(&mut State, usize) + Clone + 'static) -> El {
    let mut group = row().key(key.to_string()).h(32.0).padding(2.0).gap(2.0).radius(10.0).fill(t.hover());
    for (i, name) in options.iter().enumerate() {
        let pick = on_pick.clone();
        let item_key = format!("{key}-{i}");
        let mut b = el()
            .key(item_key.clone())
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
        group = group.child(crate::ripple::on(b, &item_key, 8.0, t.text, 0.12));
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

/// A switch bound to the draft: `get` reads it off the view's values, `set` writes the new state.
fn draft_switch(s: &State, on: bool, label: &str, set: impl Fn(&mut SettingsDraft, bool) + 'static) -> El {
    crate::controls::switch(s, format!("switch-{label}"), on, label, move |s: &mut State| {
        let next = !on;
        edit(s, |d| set(d, next));
    })
}

fn section(s: &State) -> El {
    let t = &s.theme;
    let (key, name, _) = SECTIONS[s.settings.section.min(SECTIONS.len() - 1)];
    let (view, _live) = view_of(s);
    let values = view.values();
    let rows: Vec<El> = match key {
        "device" => DEVICE.iter().enumerate().map(|(i, f)| setting_row(t, format!("row-{}", f.0), f.1, f.2, switch(s, f.0, f.1), i + 1 == DEVICE.len())).collect(),
        "look" => {
            let compact = values.density.as_ref().is_some_and(|d| d.as_str() == "compact");
            vec![
                setting_row(
                    t,
                    "scheme".into(),
                    "Colour scheme",
                    "Light or dark for this window. A server scheme in config.yml wins when you start with --live.",
                    segmented(t, "scheme-pick", &["Light", "Dark"], if s.settings.light { 0 } else { 1 }, |s, i| {
                        s.settings.light = i == 0;
                        s.set_scheme(i == 0);
                    }),
                    false,
                ),
                setting_row(
                    t,
                    "motion".into(),
                    "Reduce motion",
                    "Springs and folds become short fades. Also follows the system setting.",
                    crate::controls::switch(s, "switch-reduce-motion".into(), s.reduced, "Reduce motion", |s: &mut State| s.reduced = !s.reduced),
                    false,
                ),
                setting_row(
                    t,
                    "status".into(),
                    "Status indicators",
                    match values.status_place {
                        Some(awui_client::StatusPlace::Panel) => "The queue, todos and the recap sit in the context panel on every screen; its button counts them while it is shut.",
                        Some(awui_client::StatusPlace::Composer) => "The queue, todos and the recap sit above the composer on every screen, narrow windows too.",
                        _ => "Above the composer in a wide window; in the context panel in a narrow one, where they would cost the conversation its height.",
                    },
                    segmented(
                        t,
                        "status-pick",
                        &["Automatic", "Context panel", "Composer"],
                        match values.status_place {
                            Some(awui_client::StatusPlace::Panel) => 1,
                            Some(awui_client::StatusPlace::Composer) => 2,
                            _ => 0,
                        },
                        |s, i| {
                            // Automatic is the default, saved as no setting at all (as the web's form does).
                            edit(s, |d| d.values.status_place = match i { 1 => Some(awui_client::StatusPlace::Panel), 2 => Some(awui_client::StatusPlace::Composer), _ => None });
                        },
                    ),
                    false,
                ),
                setting_row(
                    t,
                    "density".into(),
                    "Density",
                    "How much air the sidebar and the tool rows keep.",
                    segmented(t, "density-pick", &["Comfortable", "Compact"], usize::from(compact), |s, i| {
                        edit(s, |d| d.values.density = Some(if i == 1 { awui_client::Density::Compact } else { awui_client::Density::Comfortable }));
                    }),
                    true,
                ),
            ]
        }
        "agents" => {
            let n = view.harnesses.len();
            view.harnesses
                .iter()
                .enumerate()
                .map(|(i, h)| {
                    let id = h.id.clone();
                    // A harness the server did not find can still be switched, but its line says why it will not start.
                    let control = draft_switch(s, h.enabled, &h.name, move |d, on| {
                        d.set_harness_enabled(&id, on);
                    });
                    let hint = if h.available { format!("{} · {}", h.id, h.detail) } else { format!("{} · {}", h.id, if h.detail.is_empty() { "not installed" } else { &h.detail }) };
                    setting_row(t, format!("agent-{}", h.id), &h.name, &hint, control, i + 1 == n)
                })
                .collect()
        }
        "tools" => {
            let n = &view.normalizer;
            vec![
                setting_row(
                    t,
                    "normalizer".into(),
                    "Tool-card decisions",
                    "Ask a small model to name what a command's output means. Off by default; spends a little.",
                    draft_switch(s, n.enabled, "Tool-card decisions", |d, on| d.values.normalizer_enabled = on),
                    false,
                ),
                setting_row(t, "normalizer-backend".into(), "Backend", "Where the question goes. Its key stays on the server.", value(t, n.backend.as_str()), false),
                setting_row(
                    t,
                    "normalizer-cache".into(),
                    "Remember decisions",
                    "Keep one answer per output, so the same result never asks twice.",
                    draft_switch(s, n.cache, "Remember decisions", |d, on| d.values.normalizer_cache = on),
                    false,
                ),
                setting_row(
                    t,
                    "normalizer-free".into(),
                    "Allow free text",
                    "Let the model write its own label when no listed choice fits.",
                    draft_switch(s, n.allow_free_text, "Allow free text", |d, on| d.values.normalizer_allow_free_text = on),
                    true,
                ),
            ]
        }
        "network" => {
            let everywhere = values.host.as_str() == "0.0.0.0";
            let remote = if view.remote_sign_in.has_password {
                if view.remote_sign_in.username.is_empty() { "On".to_string() } else { format!("On · {}", view.remote_sign_in.username) }
            } else {
                "Off".to_string()
            };
            vec![
                setting_row(
                    t,
                    "host".into(),
                    "Listening on",
                    "Local only unless you sign in from elsewhere. Takes effect after a restart.",
                    segmented(t, "host-pick", &["This computer", "Every device"], usize::from(everywhere), |s, i| {
                        edit(s, |d| d.values.host = if i == 1 { awui_client::ListenHost::Everywhere } else { awui_client::ListenHost::Loopback });
                    }),
                    false,
                ),
                setting_row(t, "address".into(), "Address", "Where this server answers now.", value(t, &view.listen_address), false),
                setting_row(t, "remote".into(), "Remote sign-in", "A password for other devices, over your own network. Set it with `npm run set-password`.", value(t, &remote), true),
            ]
        }
        _ => {
            let roots = if view.workspace_roots.is_empty() { "None".to_string() } else { view.workspace_roots.join("  ") };
            vec![
                setting_row(t, "roots".into(), "Workspace roots", "The folders a chat may open.", value(t, &roots), false),
                setting_row(t, "state".into(), "State folder", "Where awui keeps its own notes, never your sessions.", value(t, view.state_folder.as_deref().unwrap_or("kept by the server")), true),
            ]
        }
    };
    let mut body = col().key("settings-section").w_full().max_w(880.0).gap(14.0);
    body = body.child(text(name.to_string()).font(TextStyle::new(17.0, 600.0).lh(24.0)).color(t.text));
    if let Some(error) = &s.settings.load_error {
        body = body.child(text(format!("Could not read the server's settings: {error}")).font(theme::small()).color(t.danger).wrap());
    }
    body.child(card(t, rows))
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
    let st = &s.settings;
    let dirty = st.draft.as_ref().is_some_and(SettingsDraft::dirty);
    let (words, tint) = if let Some(refusal) = &st.refusal {
        (refusal.clone(), t.danger)
    } else if st.saving {
        ("Saving…".to_string(), t.muted)
    } else if let Some(note) = &st.restart_note {
        (note.clone(), t.warn)
    } else if st.saved {
        ("All changes saved.".to_string(), t.ok)
    } else if dirty {
        ("You have unsaved changes.".to_string(), t.text_2)
    } else {
        ("Changes apply when you save.".to_string(), t.muted)
    };
    let ready = dirty && !st.saving;
    row()
        .key("settings-save")
        .w_full()
        .h(60.0)
        .px(20.0)
        .gap(12.0)
        .center_y()
        .child(text(words).font(theme::small()).color(tint).wrap().min_w(0.0))
        .child(el().grow(1.0))
        .child(
            row().key("settings-discard").child(crate::ripple::on(
                Button::new("Discard")
                    .variant(ButtonVariant::Ghost)
                    .on_press(|s: &mut State| {
                        if let Some(d) = s.settings.draft.as_mut() {
                            d.discard();
                        }
                        s.settings.refusal = None;
                        s.settings.saved = false;
                    })
                    .build(&s.kit)
                    .key("discard-button")
                    .opacity(if dirty { 1.0 } else { 0.0 }),
                "discard-button",
                8.0,
                t.text,
                0.12,
            )),
        )
        .child(crate::ripple::on(
            Button::new(if st.saving { "Saving" } else if st.saved && !dirty { "Saved" } else { "Save" })
                .variant(ButtonVariant::Contrast)
                .on_press(|s: &mut State| s.save_settings())
                .build(&s.kit)
                .key("save-button")
                .opacity(if ready || st.saved { 1.0 } else { 0.45 }),
            "save-button",
            8.0,
            t.inverse_fg,
            0.20,
        ))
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

    #[test]
    fn the_sample_draft_starts_clean_and_a_switch_makes_it_dirty() {
        let mut draft = sample_draft();
        assert!(!draft.dirty());
        assert_eq!(draft.view().harnesses.len(), 8);
        assert!(draft.set_harness_enabled("grok", false));
        assert!(draft.dirty());
        assert_eq!(draft.patch()["harnessesOff"], serde_json::json!(["grok"]));
        draft.discard();
        assert!(!draft.dirty());
    }

    #[test]
    fn the_last_enabled_agent_cannot_be_switched_off() {
        let mut draft = sample_draft();
        let ids: Vec<String> = draft.view().harnesses.iter().map(|h| h.id.clone()).collect();
        for id in &ids[..ids.len() - 1] {
            draft.set_harness_enabled(id, false);
        }
        assert!(!draft.set_harness_enabled(&ids[ids.len() - 1], false), "one agent must stay on");
    }
}
