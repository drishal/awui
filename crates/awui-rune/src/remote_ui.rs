//! A session that lives on another computer: sidebar and header chips, link-loss banners, and
//! the start-on target. View wording lives in `awui_view::computers`; this file draws it and owns
//! only the window's timers, cached target catalog, and request lifecycle.

use awui_client::Computer;
use awui_view::computers::{self as words, BannerKind, RemoteChat};
use rune::{Align, Color, El, GrowthSpec, LoopSpec, Side, Transition, col, el, row, text};

use crate::State;
use crate::theme::{self, Theme};
use crate::ui::{icon, icons};

/// The remote start catalog, cached when complete. The UI must never send it before this arrives.
#[derive(Default)]
pub struct RemoteLink {
    pub chat: Option<String>,
    pub online: Option<bool>,
    pub lost_at: Option<f64>,
    pub back_at: Option<f64>,
    pub scene: Option<RemoteChat>,
    pub target: Option<String>,
    pub target_menu: bool,
    /// The footer presence menu: one real computer action at a time.
    pub presence: Option<String>,
    pub filter: Option<String>,
    pub loading: bool,
    pub error: Option<String>,
    pub catalog: Option<(String, words::LinkedCatalog)>,
    pub folders: Vec<(String, awui_client::Workspace)>,
    pub seq: u64,
    pub last_loaded: Option<String>,
}

pub enum RemoteReply {
    Catalog { seq: u64, computer: String, result: Result<awui_client::RemoteCatalogResponse, String> },
}

/// Snapshot identity, then row, then fixture. The proxy reports authoritative link facts.
pub fn open_remote(s: &State) -> Option<RemoteChat> {
    if let Some(chat) = &s.remote.scene { return Some(chat.clone()); }
    if let Some(chat) = s.session.as_ref().and_then(|session| words::remote_chat(&session.value)) { return Some(chat); }
    let info = s.open_row.and_then(|i| s.rows.get(i)).and_then(|r| r.computer.as_ref())?;
    let online = words::info_online(info);
    Some(RemoteChat { id: info.id.clone(), name: info.name.clone(), online, reconnecting: false, read_only: !online, last_update_ms: None })
}

/// Observe transitions once per frame before the chat fold, not only when a stream is running.
pub fn observe(s: &mut State, now_ms: f64) -> bool {
    let chat_id = s.session.as_ref().map(|session| session.chat_id.clone()).or_else(|| s.open_row.and_then(|i| s.rows.get(i)).map(|r| r.id.clone()));
    let key = (chat_id, open_remote(s).map(|remote| (remote.id, remote.online, remote.reconnecting, remote.read_only)));
    if s.remote.scene.is_some() { return false; }
    let before = (s.remote.chat.clone(), s.remote.online, s.remote.lost_at, s.remote.back_at);
    if s.remote.chat != key.0 {
        s.remote.chat = key.0;
        s.remote.online = key.1.as_ref().map(|remote| remote.1);
        s.remote.lost_at = key.1.as_ref().filter(|remote| !remote.1).map(|_| now_ms);
        s.remote.back_at = None;
    }
    let Some(remote) = key.1 else { return before.0 != s.remote.chat };
    match (s.remote.online, remote.1) {
        (Some(true), false) => { s.remote.lost_at = Some(now_ms); s.remote.back_at = None; }
        (Some(false), true) => { s.remote.lost_at = None; s.remote.back_at = Some(now_ms); }
        _ => {}
    }
    s.remote.online = Some(remote.1);
    if s.remote.back_at.is_some_and(|at| now_ms - at >= words::BACK_ONLINE_MS) { s.remote.back_at = None; }
    before != (s.remote.chat.clone(), s.remote.online, s.remote.lost_at, s.remote.back_at)
}

/// Fixed-height info chip aligned with the neighboring chips, even for tiny run labels.
pub fn chip(t: &Theme, key: &str, name: &str, online: bool, h: f32) -> El {
    let ink = if online { t.text_2 } else { t.muted };
    row()
        .key(key.to_string()).h(h).px(if h < 22.0 { 8.0 } else { 10.0 }).py(if h < 22.0 { 7.0 } else { 8.0 }).gap(5.0).radius(h / 2.0).center_y().min_w(0.0)
        .fill(t.hover()).border(1.0, t.hairline())
        .label(format!("{}{}", words::on_computer(name), if online { "" } else { ", offline" }))
        .child(icon("monitor", icons::MONITOR, 12.0, ink))
        .child(text(words::on_computer(name)).font(theme::label()).color(ink).truncate().min_w(0.0))
}

pub fn header_chip(s: &State) -> Option<El> {
    let remote = open_remote(s)?;
    Some(chip(&s.theme, "computer-chip", &remote.name, remote.online, 30.0))
}

fn tone(t: &Theme, kind: BannerKind) -> (Color, Color, Color) {
    match kind {
        BannerKind::Reconnecting | BannerKind::Offline => (t.warn.alpha(0.12), t.warn.alpha(0.35), t.warn),
        BannerKind::BackOnline => (t.ok.alpha(0.12), t.ok.alpha(0.35), t.ok),
        BannerKind::ReadOnly => (t.hover(), t.hairline(), t.muted),
    }
}

/// The banner occupies layout height above the scroller, so a prompt never draws underneath it.
pub fn banner(s: &State) -> El {
    let wrap = col().key("remote-banner-wrap").w_full().items_center().growth(GrowthSpec::default());
    let Some(remote) = open_remote(s) else { return wrap };
    let Some(b) = words::banner(&remote, s.remote.lost_at, s.remote.back_at, crate::wall_ms(), crate::local_offset_ms()) else { return wrap };
    let t = &s.theme;
    let (fill, border, ink) = tone(t, b.kind);
    let glyph = match b.kind {
        BannerKind::Reconnecting => { let rays = icon("glyph", icons::RAYS, 14.0, ink); if s.reduced { rays } else { crate::indicator::indicator(rays, LoopSpec::rotation(theme::PULSE_SECONDS)) } }
        BannerKind::Offline | BannerKind::ReadOnly => icon("glyph", icons::MONITOR, 14.0, ink),
        BannerKind::BackOnline => icon("glyph", icons::CHECK, 14.0, ink),
    };
    let mut bar = row()
        .key(format!("remote-banner-{:?}", b.kind)).w_full().min_h(40.0).px(12.0).py(6.0).gap(8.0).radius(12.0).center_y()
        .fill(fill).border(1.0, border).role("status").label(b.text.clone())
        .transition(Transition::opacity()).transition_motion(theme::ENTER, theme::LEAVE)
        .child(el().size(14.0, 14.0).center().child(glyph))
        .child(text(b.text.clone()).font(theme::small()).color(t.text_2).truncate().grow(1.0).min_w(0.0));
    if b.retry { bar = bar.child(retry_pill(t)); }
    wrap.child(col().key("remote-banner-col").w_full().max_w(crate::ui::chat_col(s)).px(20.0).pt(12.0).child(bar))
}

fn retry_pill(t: &Theme) -> El {
    let pill = row()
        .key("remote-retry").role("button").label("Retry").focusable(true).h(30.0).px(12.0).radius(15.0).center_y()
        .fill(t.hover()).border(1.0, t.hairline()).hover(t.active()).motion(theme::SPRING)
        .press_scale(theme::PILL_PRESS).press_motion(theme::PRESS_DOWN, theme::PRESS_UP)
        .on_press(|s: &mut State| {
            if let Some(i) = s.open_row {
                s.open_row(i);
                // Refreshing history never fabricates an online transition; the proxy stream clears the banner.
                s.remote.lost_at = Some(crate::wall_ms());
                s.remote.online = Some(false);
            }
        })
        .child(text("Retry").font(theme::label()).color(t.text));
    crate::ripple::on(pill, "remote-retry", 15.0, t.text, 0.16)
}

fn computers(s: &State) -> &[Computer] {
    s.computers.data.as_ref().map_or(&[], |data| data.computers.as_slice())
}

/// Only a target capable of running a chat may be selected.
pub fn target(s: &State) -> Option<&Computer> {
    s.remote.target.as_deref().and_then(|id| computers(s).iter().find(|computer| computer.id == id)).filter(|computer| words::target_refusal(computer).is_none())
}

/// Start a catalog request once; a response cannot overwrite the form while another target is current.
pub fn load_catalog(s: &mut State, computer: String) -> bool {
    if s.remote.loading || s.remote.last_loaded.as_deref() == Some(computer.as_str()) { return false; }
    s.remote.loading = true;
    s.remote.seq = s.remote.seq.wrapping_add(1);
    s.remote.error = None;
    s.remote.last_loaded = None;
    let seq = s.remote.seq;
    let Some(client) = s.start_client() else { s.remote.last_loaded = Some(computer); s.start.catalog = Default::default(); return false; };
    let (tx, rx) = std::sync::mpsc::channel();
    s.remote_rx = Some(rx);
    std::thread::spawn(move || {
        let result = client.remote_catalog(&computer).map_err(|error| error.to_string());
        let _ = tx.send(RemoteReply::Catalog { seq, computer, result });
    });
    true
}

/// One server response per target. State is changed only after all fields have arrived, because
/// mixed local and remote choices would be an especially confusing start screen.
pub fn receive(s: &mut State) -> Option<bool> {
    let RemoteReply::Catalog { seq, computer, result } = s.remote_rx.as_ref()?.try_recv().ok()?;
    s.remote.loading = false;
    if seq != s.remote.seq || s.remote.target.as_deref() != Some(computer.as_str()) { return Some(true); }
    match result {
        Ok(answer) => match words::LinkedCatalog::from_answer(&answer, Some(&s.start.harness)) {
            Ok(data) => {
                s.remote.folders = answer.folders.iter().map(|folder| (folder.id.clone(), awui_client::Workspace { id: folder.id.clone(), name: folder.name.clone(), path: folder.path.clone(), direnv: None })).collect();
                s.remote.catalog = Some((computer.clone(), data.clone()));
                s.start.harness = data.harness;
                s.start.workspace = Some(data.workspace);
                s.start.catalog = awui_client::ModelCatalog { models: data.models, thinking_levels: data.thinking_levels, permission_modes: data.permission_modes, ..Default::default() };
                s.start.loading = false;
                s.start.model_name = data.model.as_deref().unwrap_or("Default model").into();
                s.remote.last_loaded = Some(computer);
                s.apply_start_catalog(s.start.catalog.clone());
            }
            Err(error) => { s.remote.error = Some(error); s.start.loading = false; }
        },
        Err(error) => { s.remote.error = Some(error); s.start.loading = false; }
    }
    Some(true)
}

/// Define the complete restore behavior at another target: clear the stale catalog even when a read fails.
pub fn choose_target(s: &mut State, id: Option<String>) {
    s.remote.target = id;
    s.remote.target_menu = false;
    s.remote.error = None;
    s.start.menu = None;
    s.start.loading = true;
    s.start.error = None;
    s.start.model = None;
    s.start.thinking.clear();
    s.start.permission = None;
    s.start.catalog = Default::default();
    s.remote.folders.clear();
    s.remote.last_loaded = None;
    s.load_start_config(false);
    s.draft.focused = true;
}

pub fn target_chip(s: &State) -> Option<El> {
    if !computers(s).iter().any(|computer| words::target_refusal(computer).is_none()) { return None; }
    let t = &s.theme;
    let label = words::target_label(target(s));
    let open = s.remote.target_menu;
    Some(row()
        .key("start-computer").role("button").label(format!("Start on: {label}")).focusable(true).expanded(open)
        .h(32.0).px(12.0).gap(6.0).radius(8.0).center_y().fill(if open { t.active() } else { t.hover() }).hover(t.active()).motion(theme::SPRING)
        .on_press(|s: &mut State| {
            let open = !s.remote.target_menu;
            s.close_pops();
            s.start.menu = None;
            s.remote.target_menu = open;
        })
        .child(icon("monitor", icons::MONITOR, 13.0, t.muted))
        .child(text(label).font(theme::pill_label()).color(t.text_2).truncate().max_w(160.0))
        .child(icon("chevron", icons::CHEVRON_DOWN, 12.0, t.muted).rotate(if open { std::f32::consts::PI } else { 0.0 }).rotate_motion(theme::PILL_TURN)))
}

fn target_item(s: &State, key: String, name: &str, note: &str, id: Option<String>, chosen: bool, enabled: bool) -> El {
    let t = &s.theme;
    let ink = if !enabled { t.muted } else if chosen { t.accent } else { t.text };
    let r = row()
        .key(key.clone()).role("menuitem").label(format!("{name}, {note}")).focusable(enabled).w_full().min_h(36.0).px(10.0).py(5.0).gap(8.0).radius(8.0).center_y()
        .fill(if chosen { t.accent.alpha(0.14) } else { Color::TRANSPARENT }).hover(if enabled { t.hover() } else { Color::TRANSPARENT }).opacity(if enabled { 1.0 } else { 0.6 })
        .on_press(move |s: &mut State| if enabled { choose_target(s, id.clone()); })
        .child(icon("monitor", icons::MONITOR, 13.0, if chosen { t.accent } else { t.muted }))
        .child(text(name.to_string()).font(theme::body_medium_13()).color(ink).truncate().min_w(0.0))
        .child(el().grow(1.0))
        .child(text(note.to_string()).font(theme::label()).color(t.muted))
        .child(if chosen { icon("chosen", icons::CHECK, 14.0, t.accent) } else { el().size(14.0, 14.0) });
    crate::ripple::row(r, &key, 8.0, t.text, 0.16)
}

pub fn target_menu(s: &State, layer: &mut Vec<El>) {
    if !s.remote.target_menu || computers(s).is_empty() { return; }
    let t = &s.theme;
    let here = s.computers.data.as_ref().map(|data| data.this_computer.name.clone()).filter(|name| !name.is_empty());
    let mut menu = col()
        .key("start-computer-menu").role("menu").label("Start on").focus_group().anchored("start-computer".to_string(), Side::Top, Align::Start, 8.0)
        .w(300.0).padding(6.0).gap(2.0).radius(12.0).fill(t.raised()).border(1.0, t.hairline())
        .on_escape(|s: &mut State, tx: &mut rune::Tx| { s.remote.target_menu = false; tx.focus("start-computer", true); })
        .transition(theme::picker(8.0)).transition_motion(theme::PICK_IN, theme::PICK_OUT);
    let this_note = here.unwrap_or_else(|| "here".to_string());
    menu = menu.child(target_item(s, "start-computer-here".into(), "This computer", &this_note, None, s.remote.target.is_none(), true));
    for (i, computer) in computers(s).iter().enumerate() {
        let enabled = words::target_refusal(computer).is_none();
        menu = menu.child(target_item(s, format!("start-computer-{i}"), words::shown_name(computer), &words::target_note(computer), Some(computer.id.clone()), s.remote.target.as_deref() == Some(computer.id.as_str()), enabled));
    }
    layer.push(crate::ui::float_shadow(menu, t));
}

/// The footer presence strip's one mark per computer. It never invents a row offline.
pub fn presence(s: &State) -> Option<El> {
    let list = computers(s);
    if list.is_empty() { return None; }
    let t = &s.theme;
    let mut strip = row().key("computer-presence").gap(2.0).center_y();
    for computer in list.iter().take(5) {
        let id = computer.id.clone();
        let label = format!("{} · {}", words::shown_name(computer), words::target_note(computer));
        let open = s.remote.presence.as_deref() == Some(id.as_str());
        strip = strip.child(el()
            .key(format!("presence-{id}")).role("button").label(label).focusable(true).size(24.0, 24.0).radius(12.0).center()
            .fill(if open { t.active() } else { t.hover() }).hover(t.active()).motion(theme::SPRING)
            .child(icon("monitor", icons::MONITOR, 12.0, if matches!(words::dot_tone(computer), words::DotTone::Online) { t.ok } else { t.muted }))
            .on_press(move |s: &mut State| { s.remote.presence = (!open).then(|| id.clone()); }));
    }
    if list.len() > 5 { strip = strip.child(text(format!("+{}", list.len() - 5)).font(theme::label()).color(t.muted).px(4.0)); }
    Some(strip)
}

/// The selected presence mark's actions: browse its rows, start on it, or edit its grants.
fn presence_action(s: &State, name: &str, note: &str, press: impl Fn(&mut State) + 'static) -> El {
    let key = format!("presence-action-{name}");
    let r = row().key(key.clone()).role("menuitem").label(format!("{name}, {note}")).focusable(true).w_full().h(32.0).px(12.0).radius(8.0).center_y()
        .hover(s.theme.hover()).on_press(press).child(text(note).font(theme::small()).color(s.theme.text).truncate());
    crate::ripple::row(r, &key, 8.0, s.theme.text, 0.16)
}

pub fn presence_menu(s: &State, layer: &mut Vec<El>) {
    let Some(id) = s.remote.presence.clone() else { return };
    let Some(computer) = computers(s).iter().find(|computer| computer.id == id).cloned() else { return };
    let name = words::shown_name(&computer).to_string();
    let mut menu = col().key("computer-presence-menu").role("menu").label(format!("{name} actions"))
        .anchored(format!("presence-{id}"), Side::Top, Align::Start, 8.0).w(240.0).padding(6.0).gap(2.0).radius(12.0)
        .fill(s.theme.raised()).border(1.0, s.theme.hairline()).on_escape(|s: &mut State, _tx| s.remote.presence = None)
        .transition(theme::pop_up()).transition_motion(theme::SPRING_ANIM, theme::LEAVE);
    let filtering = s.remote.filter.as_deref() == Some(id.as_str());
    let filter_label = if filtering { "Show all computers' sessions".to_string() } else { format!("Show {name}'s sessions") };
    menu = menu.child(presence_action(s, "filter", &filter_label, move |s| {
        s.remote.filter = if filtering { None } else { Some(id.clone()) };
        s.remote.presence = None;
        s.inbox = crate::inbox::inbox_for(&s.sessions, crate::wall_ms(), s.remote.filter.as_deref());
    }));
    let can_start = words::target_refusal(&computer).is_none();
    let target_id = computer.id.clone();
    let start_label = if can_start { format!("New chat on {name}") } else { "Cannot start a chat here".to_string() };
    menu = menu.child(presence_action(s, "start", &start_label, move |s| {
        if can_start {
            s.remote.presence = None;
            s.show_start();
            choose_target(s, Some(target_id.clone()));
        }
    }));
    menu = menu.child(presence_action(s, "settings", "Computer settings", move |s| {
        s.remote.presence = None;
        s.open_settings();
        s.settings.section = crate::settings_ui::section_at("computers");
    }));
    layer.push(menu);
}

#[cfg(test)]
mod tests {
    use super::*;
    fn remote_row(s: &mut State, state: awui_client::ComputerState) {
        let info = awui_client::ComputerInfo { id: "d1".into(), name: "Desk".into(), state };
        if let Some(row) = s.rows.get_mut(0) { row.computer = Some(info); } else { panic!("demo rows") }
        s.open_row = Some(0);
    }
    #[test]
    fn a_lost_link_is_timed_and_return_shows_back_online() {
        let mut s = State::new();
        s.session = None;
        remote_row(&mut s, awui_client::ComputerState::Online);
        assert!(observe(&mut s, 0.0));
        assert!(!observe(&mut s, 0.0));
        remote_row(&mut s, awui_client::ComputerState::Offline);
        assert!(observe(&mut s, 1000.0));
        assert_eq!(s.remote.lost_at, Some(1000.0));
        remote_row(&mut s, awui_client::ComputerState::Online);
        assert!(observe(&mut s, 2000.0));
        assert_eq!(s.remote.back_at, Some(2000.0));
        assert!(observe(&mut s, 2000.0 + words::BACK_ONLINE_MS));
    }
    #[test]
    fn a_catalog_keeps_the_target_folders_and_its_default_choices() {
        let mut s = State::new();
        crate::computers_ui::set_data(&mut s, crate::fixture::computers());
        let id = crate::fixture::computers().computers[0].id.clone();
        choose_target(&mut s, Some(id.clone()));
        assert!(s.remote.folders.is_empty());
        assert!(s.start.model.is_none() && s.start.permission.is_none());
        let answer: awui_client::RemoteCatalogResponse = serde_json::from_value(serde_json::json!({
            "folders": [{"id":"project-id", "name":"Target project", "path":"/target/project"}],
            "harnesses": [{"id":"fake", "displayName":"Fake", "available":true, "supportsReadOnlyOpen":false, "models":[], "permissionModes":[], "thinkingLevels":[]}]
        })).unwrap();
        let catalog = words::LinkedCatalog::from_answer(&answer, None).unwrap();
        s.remote.folders = answer.folders.iter().map(|folder| (folder.id.clone(), awui_client::Workspace { id: folder.id.clone(), name: folder.name.clone(), path: folder.path.clone(), direnv: None })).collect();
        s.start.workspace = Some(catalog.workspace);
        assert_eq!(s.remote.folders[0].1.id, "project-id");
        assert_eq!(s.start.workspace.as_ref().unwrap().name, "Target project");
        assert_eq!(catalog.permission, None, "an unset choice stays the target's default");
    }

    #[test]
    fn the_target_chip_requires_a_writable_computer() {
        let mut s = State::new();
        s.session = None;
        remote_row(&mut s, awui_client::ComputerState::Online);
        assert_eq!(open_remote(&s).map(|r| r.name), Some("Desk".into()));
        assert!(target_chip(&s).is_none());
        crate::computers_ui::set_data(&mut s, crate::fixture::computers());
        assert!(target_chip(&s).is_some());
        assert!(target(&s).is_none());
    }
}
