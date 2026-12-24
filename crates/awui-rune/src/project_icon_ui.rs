//! A project's icon (`ProjectIconDialog.tsx`, `ProjectBadge.tsx`, `project-icons.ts`): the badge a folder
//! wears in the sidebar and on the start folder chip — the person's pick (a glyph, or a letter or two, in one
//! of the six badge hues), else the repository's raster logo, else the glyph of what the folder holds, else its
//! monogram letter. The pick is the server's, for every device; "Use automatic" drops it. A logo that will not
//! load falls back to the detected glyph, then the letter, exactly as the web's broken `<img>` does.
use awui_api::project_icon::{PROJECT_GLYPHS, ProjectIcon, ProjectIconPick, glyph_name, parse_icon};
use awui_view::project_badge::{BadgeFace, automatic_label, badge_face, badge_hue, project_slots};
use rune::{El, SurfaceFit, TextEdit, TextStyle, col, el, row, text};

use crate::theme::{self, Theme, srgb_mix};
use crate::ui::{SmallTone, icon, icons};
use crate::State;

/// The dialog's own state: the workspace being dressed, the server's folded icon for it, and the unsaved pick
/// being previewed. A save goes to the server the dialog opened against and its answer is laid over the
/// overview's icons at once, so every badge changes before the next session list.
#[derive(Debug, Default)]
pub struct ProjectIconState {
    pub open: bool,
    pub base: Option<String>,
    pub workspace: Option<awui_client::Workspace>,
    pub icon: Option<ProjectIcon>,
    pub glyph: Option<String>,
    pub text: TextEdit,
    pub hue: Option<u8>,
    pub busy: bool,
    pub error: Option<String>,
}

/// What a save worker sends back: the workspace it dressed and the folded icon the server answered with
/// (`None` when the workspace now shows only its letter).
#[derive(Debug)]
pub struct Reply {
    pub workspace_id: String,
    pub icon: Option<ProjectIcon>,
    pub result: Result<(), String>,
}

fn client(s: &State) -> Option<awui_client::Client> {
    s.project_icon.base.as_ref().and_then(|base| awui_client::Client::new(base).ok())
}

/// The server's folded icon for one workspace, from the overview every badge already reads.
pub fn icon_of(s: &State, workspace_id: &str) -> Option<ProjectIcon> {
    s.sessions.icons.get(workspace_id).and_then(parse_icon)
}

/// The sidebar slot for a project: its set's stepped hue (`projectSlots`), by workspace id.
fn slot_of(s: &State, _workspace_id: &str, name: &str) -> Option<u8> {
    let names: Vec<String> = s.sessions.workspaces.iter().map(|workspace| workspace.name.clone()).collect();
    project_slots(&names).get(name).copied()
}

/// The badge hue's theme colour: tokens.css's `--badge-1..6` (info, thinking, orange, danger, ok, link).
pub fn badge_color(t: &Theme, slot: u8) -> rune::Color {
    match slot {
        1 => t.info,
        2 => t.thinking,
        3 => t.orange,
        4 => t.danger,
        5 => t.ok,
        _ => t.link,
    }
}

/// The glyph slug's drawn icon (`ProjectGlyph.tsx`'s paths, `icons.rs`'s `PGLYPH_*`).
pub fn glyph_for(slug: &str) -> icons::Glyph {
    match slug {
        "nix" => icons::PGLYPH_NIX,
        "home" => icons::PGLYPH_HOME,
        "braces" => icons::BRACES,
        "gear" => icons::PGLYPH_GEAR,
        "python" => icons::PGLYPH_PYTHON,
        "box" => icons::PGLYPH_BOX,
        "globe" => icons::PGLYPH_GLOBE,
        "terminal" => icons::PGLYPH_TERMINAL,
        "book" => icons::PGLYPH_BOOK,
        "bot" => icons::PGLYPH_BOT,
        "pi" => icons::PGLYPH_PI,
        "flask" => icons::PGLYPH_FLASK,
        "palette" => icons::PGLYPH_PALETTE,
        "database" => icons::PGLYPH_DATABASE,
        "spark" => icons::PGLYPH_SPARK,
        _ => icons::PGLYPH_FOLDER,
    }
}

/// The image-store key a project's logo is kept under.
pub fn logo_key(workspace_id: &str) -> String {
    format!("project-logo:{workspace_id}")
}

/// Ask for the logos of every project whose icon names one, once each. Called while polling: the store
/// dedupes, and a lost logo stays lost until a new overview arrives with a new mount.
pub fn request_logos(s: &mut State) {
    let wanted: Vec<String> = s
        .sessions
        .icons
        .iter()
        .filter(|(id, value)| s.images.state(&logo_key(id)).is_none() && parse_icon(value).is_some_and(|icon| icon.logo == Some(true)))
        .map(|(id, _)| id.clone())
        .collect();
    // Asked from every poll, so a client is made only when a logo is still unread.
    if wanted.is_empty() { return; }
    let Some(client) = s.start_client() else { return };
    for id in wanted {
        s.images.request(&logo_key(&id), crate::image_store::Source::ProjectLogo { client: client.clone(), id });
    }
}

/// Draw one project's badge: the face `badge_face` chooses, in the hue `badge_hue` chooses, at `size`.
/// A logo draws its decoded picture when the store holds it and falls back to the kind or the letter when
/// it does not, as the web's broken logo does.
pub fn badge_el(s: &State, workspace_id: Option<&str>, name: &str, size: f32, radius: f32, font: rune::TextStyle) -> El {
    let icon = workspace_id.and_then(|id| icon_of(s, id));
    badge_for(s, workspace_id, icon.as_ref(), name, size, radius, font, None)
}

/// Draw a badge for an icon value directly (the picker's unsaved preview).
pub fn badge_for(
    s: &State,
    workspace_id: Option<&str>,
    folded: Option<&ProjectIcon>,
    name: &str,
    size: f32,
    radius: f32,
    font: rune::TextStyle,
    slot: Option<u8>,
) -> El {
    let t = &s.theme;
    let hue = badge_color(t, badge_hue(folded, slot, name));
    let ink = srgb_mix(hue, t.text, 0.16);
    let face = badge_face(folded);
    let logo_picture = match (&face, workspace_id) {
        (BadgeFace::Logo, Some(id)) => s.images.picture(&logo_key(id)),
        _ => None,
    };
    let glyph_size = (size * 0.8).round();
    let content: El = match &face {
        BadgeFace::Text(words) => {
            let px = (size * 0.75).clamp(9.0, 16.0);
            text(words.clone()).font(rune::TextStyle::new(px, 700.0).lh(px + 4.0)).color(ink)
        }
        BadgeFace::Glyph(slug) => icon(el_key(), glyph_for(slug), glyph_size, ink),
        BadgeFace::Logo if logo_picture.is_some() => el()
            .key("badge-logo")
            .size(size, size)
            .radius(radius)
            .clip_rounded(radius)
            .pixels_fit(&logo_picture.expect("checked above").pixels, SurfaceFit::Fill),
        BadgeFace::Logo => match folded.and_then(|folded| folded.kind.as_ref()) {
            Some(kind) => icon(el_key(), glyph_for(kind), glyph_size, ink),
            None => text(awui_view::project_badge::project_monogram(name).letter).font(font).color(ink),
        },
        BadgeFace::Letter => text(awui_view::project_badge::project_monogram(name).letter).font(font).color(ink),
    };
    let face_key = match &face {
        BadgeFace::Text(_) => "text",
        BadgeFace::Glyph(_) => "glyph",
        BadgeFace::Logo => "logo",
        BadgeFace::Letter => "letter",
    };
    el()
        .key(format!("project-badge-{face_key}"))
        .size(size, size)
        .radius(radius)
        .center()
        .fill(if face == BadgeFace::Logo && logo_picture.is_some() {
            rune::Color::TRANSPARENT
        } else {
            hue.alpha(0.22)
        })
        .child(content)
}

fn el_key() -> &'static str {
    "badge-glyph"
}

/// Open the picker for one workspace, seeded from the server's folded icon for it.
pub fn open_for(s: &mut State, workspace: awui_client::Workspace) {
    let icon = icon_of(s, &workspace.id);
    let pick = icon.as_ref().and_then(|icon| icon.pick.clone());
    s.project_icon = ProjectIconState {
        open: true,
        base: crate::live_base(),
        workspace: Some(workspace),
        glyph: pick.as_ref().and_then(|pick| pick.glyph.clone()),
        text: TextEdit::new(pick.as_ref().and_then(|pick| pick.text.clone()).unwrap_or_default().as_str()),
        hue: pick.as_ref().and_then(|pick| pick.hue),
        icon,
        ..Default::default()
    };
    s.project_icon.text.focused = false;
    if let Some(workspace) = s.project_icon.workspace.clone() {
        s.images.request(
            &logo_key(&workspace.id),
            crate::image_store::Source::ProjectLogo {
                client: match client(s) {
                    Some(client) => client,
                    None => return,
                },
                id: workspace.id.clone(),
            },
        );
    }
}

/// Open the picker over the start screen's chosen folder, as the folder menu's "Set an icon…" does.
pub fn open(s: &mut State) {
    let Some(workspace) = s.start.workspace.clone() else { return };
    s.start.menu = None;
    open_for(s, workspace);
}

pub fn close(s: &mut State) {
    s.project_icon.open = false;
    s.draft.focused = true;
}

/// The unsaved pick, worded as the web's dialog words it: typed text (two characters) over a glyph, each with
/// the chosen hue; a hue alone is still a pick; nothing chosen is `None`.
pub fn pick_of(state: &ProjectIconState) -> Option<ProjectIconPick> {
    let typed: String = state.text.text.trim().chars().take(2).collect();
    if !typed.is_empty() {
        return Some(ProjectIconPick { glyph: None, text: Some(typed), hue: state.hue });
    }
    if let Some(glyph) = &state.glyph {
        return Some(ProjectIconPick { glyph: Some(glyph.clone()), text: None, hue: state.hue });
    }
    state.hue.map(|hue| ProjectIconPick { hue: Some(hue), ..Default::default() })
}

/// The badge as it will be: the unsaved pick laid over what the server found for this project.
fn preview_icon(state: &ProjectIconState) -> ProjectIcon {
    let mut preview = state.icon.clone().unwrap_or_default();
    preview.pick = pick_of(state);
    preview
}

fn send(s: &mut State, clear: bool) {
    if s.project_icon.busy {
        return;
    }
    let Some(workspace) = s.project_icon.workspace.clone() else { return };
    let Some(client) = client(s) else { return };
    let pick = pick_of(&s.project_icon);
    s.project_icon.busy = true;
    s.project_icon.error = None;
    let (tx, rx) = std::sync::mpsc::channel();
    s.project_icon_rx = Some(rx);
    std::thread::spawn(move || {
        let answer = if clear || pick.is_none() {
            client.clear_project_icon(&workspace.id)
        } else {
            client.set_project_icon(&workspace.id, pick.as_ref().expect("checked above"))
        };
        let _ = tx.send(match answer {
            Ok(icon) => Reply { workspace_id: workspace.id.clone(), icon, result: Ok(()) },
            Err(error) => Reply { workspace_id: workspace.id.clone(), icon: None, result: Err(error.to_string()) },
        });
    });
}

/// Save the previewed pick for every device.
pub fn save(s: &mut State) {
    send(s, false);
}

/// Drop the pick: the badge goes back to its logo, its kind, or its letter.
pub fn use_automatic(s: &mut State) {
    send(s, true);
}

/// Fold a save answer in: the icon is laid over the overview's icons at once and the dialog closes; a refusal
/// stays open with its reason, as the web's dialog does.
pub fn receive(s: &mut State, reply: Reply) -> bool {
    if !s.project_icon.open {
        return false;
    }
    s.project_icon.busy = false;
    match reply.result {
        Ok(()) => {
            match reply.icon {
                Some(icon) => {
                    s.sessions.icons.insert(reply.workspace_id.clone(), serde_json::to_value(icon).unwrap_or(serde_json::Value::Null));
                }
                None => {
                    s.sessions.icons.remove(&reply.workspace_id);
                }
            }
            close(s);
        }
        Err(error) => s.project_icon.error = Some(error),
    }
    true
}

// ------------------------------------------------------------------ drawing

fn field_label(t: &Theme, words: &str) -> El {
    text(words.to_string()).font(TextStyle::new(11.5, 400.0).lh(17.25)).color(t.muted)
}

/// The picker over the whole app, in the shared web dialog shell: preview, glyphs, text, hues, actions.
pub fn dialog(s: &State, window: (f32, f32)) -> Option<El> {
    if !s.project_icon.open {
        return None;
    }
    let t = &s.theme;
    let state = &s.project_icon;
    let workspace = state.workspace.as_ref()?;
    let name = workspace.name.clone();
    let slot = slot_of(s, &workspace.id, &name);
    let preview = preview_icon(state);
    let typed = !state.text.text.trim().is_empty();
    let auto = automatic_label(state.icon.as_ref());
    let home = std::env::var("HOME").unwrap_or_default();
    let path = awui_view::project_path::short_path(&workspace.path, &home, 48.0);

    let mut body = col().key("project-icon-body").w_full().px(18.0).pb(18.0).gap(14.0);
    body = body.child(
        row()
            .key("project-icon-preview")
            .w_full()
            .gap(12.0)
            .center_y()
            .child(badge_for(s, Some(&workspace.id), Some(&preview), &name, 32.0, 8.0, theme::monogram(), slot).key("project-icon-preview-badge"))
            .child(
                col()
                    .gap(2.0)
                    .min_w(0.0)
                    .child(text(name.clone()).font(TextStyle::new(14.0, 700.0).lh(21.0)).color(t.text).truncate())
                    .child(text(format!("{path} · automatic: {auto}")).font(TextStyle::new(12.0, 400.0).lh(18.0)).color(t.muted).truncate()),
            ),
    );

    // Glyphs: eight to a row, 32 px cells, the checked one blended over card in the badge hue it will wear.
    let mut grid = col().key("project-icon-glyphs").w_full().gap(6.0);
    for chunk in PROJECT_GLYPHS.chunks(8) {
        let mut cells = row().w_full().gap(6.0);
        for slug in chunk {
            let slug = slug.to_string();
            let checked = !typed && state.glyph.as_deref() == Some(slug.as_str());
            let hue_slot = badge_hue(Some(&preview), slot, &name);
            let hue = badge_color(t, hue_slot);
            let cell_slug = slug.clone();
            cells = cells.child(
                el()
                    .key(format!("project-icon-glyph-{slug}"))
                    .role("radio")
                    .label(glyph_name(&slug))
                    .checked(checked)
                    .focusable(true)
                    .h(32.0)
                    .grow(1.0)
                    .radius(8.0)
                    .center()
                    .fill(if checked { srgb_mix(t.card(), hue, 0.22) } else { t.hover() })
                    .border(1.0, if checked { hue.alpha(0.6) } else { rune::Color::TRANSPARENT })
                    .hover(t.active())
                    .on_press(move |s: &mut State| {
                        let current = s.project_icon.glyph.clone();
                        s.project_icon.glyph = if current.as_deref() == Some(cell_slug.as_str()) { None } else { Some(cell_slug.clone()) };
                        s.project_icon.text = TextEdit::new("");
                    })
                    .child(icon(format!("project-icon-glyph-icon-{slug}"), glyph_for(&slug), 15.0, if checked { srgb_mix(hue, t.text, 0.16) } else { t.text_2 })),
            );
        }
        grid = grid.child(cells);
    }
    body = body.child(col().key("project-icon-glyph-field").w_full().gap(6.0).child(field_label(t, "Glyph")).child(grid));

    let raw_input = rune::text_input(&state.text, TextStyle::new(18.0, 400.0).lh(27.0))
        .key("project-icon-text-input")
        .single_line()
        .align(rune::Align::Center)
        .label("Or a letter or emoji")
        .placeholder("Aa", t.muted.alpha(0.7))
        .color(t.text)
        .caret(t.text, t.accent.alpha(0.2))
        .w_full()
        .grow(1.0)
        .on_edit(|s: &mut State| &mut s.project_icon.text)
        .on_submit(|s: &mut State, _tx| save(s));
    let input = row()
        .key("project-icon-text")
        .w(88.0)
        .h(41.0)
        .radius(8.0)
        .px(10.0)
        .center()
        .fill(t.bg)
        .border(1.0, if state.text.focused { t.accent } else { t.hairline_strong() })
        .on_press(|_s: &mut State, tx: &mut rune::Tx| { tx.focus("project-icon-text-input", true); })
        .child(raw_input);
    body = body.child(
        col()
            .key("project-icon-text-field")
            .gap(6.0)
            .child(field_label(t, "Or a letter or emoji"))
            .child(input),
    );

    // Colours: the automatic swatch beside the six badge hues. Checked swatches draw CSS `outline: 2px solid var(--text); outline-offset: 2px;` outside the 22px circle.
    let mut hues = row().key("project-icon-hues").gap(10.0).center_y();
    let auto_checked = state.hue.is_none();
    let mut auto_swatch = el()
        .key("project-icon-hue-auto")
        .role("radio")
        .label("Automatic colour")
        .checked(auto_checked)
        .focusable(true)
        .size(22.0, 22.0)
        .radius(11.0)
        .center()
        .fill(t.hover())
        .hover(t.active())
        .on_press(|s: &mut State| s.project_icon.hue = None)
        .child(text("A").font(TextStyle::new(10.0, 700.0).lh(15.0)).color(t.muted));
    if auto_checked {
        auto_swatch = auto_swatch.child(el().key("project-icon-hue-ring").absolute(-4.0, -4.0).size(30.0, 30.0).radius(15.0).border(2.0, t.text));
    }
    hues = hues.child(auto_swatch);
    for n in 1..=6u8 {
        let checked = state.hue == Some(n);
        let mut swatch = el()
            .key(format!("project-icon-hue-{n}"))
            .role("radio")
            .label(format!("Colour {n}"))
            .checked(checked)
            .focusable(true)
            .size(22.0, 22.0)
            .radius(11.0)
            .fill(badge_color(t, n))
            .hover(t.active())
            .on_press(move |s: &mut State| s.project_icon.hue = Some(n));
        if checked {
            swatch = swatch.child(el().key("project-icon-hue-ring").absolute(-4.0, -4.0).size(30.0, 30.0).radius(15.0).border(2.0, t.text));
        }
        hues = hues.child(swatch);
    }
    body = body.child(col().key("project-icon-colour-field").w_full().gap(6.0).child(field_label(t, "Colour")).child(hues));

    if let Some(error) = &state.error {
        body = body.child(text(error.clone()).key("project-icon-error").font(theme::small()).color(t.danger).wrap().role("alert"));
    }

    let automatic_live = !state.busy && state.icon.as_ref().is_some_and(|icon| icon.pick.is_some());
    let mut automatic = crate::ui::action(t, "project-icon-automatic", "Use automatic", SmallTone::Ghost, automatic_live, None);
    if automatic_live {
        automatic = automatic.on_press(use_automatic);
    }
    let mut save_button = crate::ui::action(t, "project-icon-save", "Save", SmallTone::Primary, !state.busy, None);
    if !state.busy {
        save_button = save_button.on_press(save);
    }
    body = body.child(
        row()
            .key("project-icon-actions")
            .w_full()
            .pt(16.0)
            .gap(8.0)
            .center_y()
            .child(el().grow(1.0))
            .child(automatic)
            .child(save_button),
    );

    Some(crate::dialog::web_shell(s, "project-icon", &format!("Icon for {name}"), 480.0, window, close, body))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn state_with(icon: Option<ProjectIcon>, text: &str, glyph: Option<&str>, hue: Option<u8>) -> ProjectIconState {
        ProjectIconState {
            text: TextEdit::new(text),
            glyph: glyph.map(str::to_string),
            hue,
            icon,
            ..Default::default()
        }
    }

    #[test]
    fn the_pick_is_text_over_glyph_with_its_hue_and_a_hue_alone_still_picks() {
        let none = state_with(None, "", None, None);
        assert_eq!(pick_of(&none), None);
        let glyph = state_with(None, "", Some("flask"), Some(3));
        assert_eq!(pick_of(&glyph), Some(ProjectIconPick { glyph: Some("flask".into()), text: None, hue: Some(3) }));
        let text = state_with(None, "  AaX ", Some("flask"), None);
        assert_eq!(pick_of(&text), Some(ProjectIconPick { text: Some("Aa".into()), ..Default::default() }), "two characters, trimmed, over the glyph");
        assert_eq!(pick_of(&state_with(None, "🦀✨x", None, None)).and_then(|pick| pick.text), Some("🦀✨".into()), "two characters, not two code units");
        assert_eq!(pick_of(&state_with(None, "", None, Some(5))), Some(ProjectIconPick { hue: Some(5), ..Default::default() }));
    }

    #[test]
    fn the_preview_lays_the_unsaved_pick_over_what_the_server_found() {
        let found = ProjectIcon { kind: Some("nix".into()), logo: Some(true), pick: None };
        let preview = preview_icon(&state_with(Some(found), "N", None, Some(2)));
        assert_eq!(preview.kind.as_deref(), Some("nix"));
        assert_eq!(preview.logo, Some(true), "the automatic face stays under the pick");
        assert_eq!(preview.pick, Some(ProjectIconPick { text: Some("N".into()), hue: Some(2), ..Default::default() }));
    }

    #[test]
    fn a_saved_icon_is_laid_over_the_overview_and_a_cleared_one_removes_it() {
        let mut s = State::new();
        s.prefs = crate::prefs::Prefs::memory();
        s.project_icon.open = true;
        s.sessions.icons.insert("ws".into(), json!({ "kind": "nix" }));
        let icon = ProjectIcon { kind: Some("nix".into()), pick: Some(ProjectIconPick { text: Some("N".into()), ..Default::default() }), ..Default::default() };
        assert!(receive(&mut s, Reply { workspace_id: "ws".into(), icon: Some(icon), result: Ok(()) }));
        assert_eq!(icon_of(&s, "ws").and_then(|icon| icon.pick).and_then(|pick| pick.text).as_deref(), Some("N"));
        assert!(!s.project_icon.open, "a save closes the dialog");
        s.project_icon.open = true;
        assert!(receive(&mut s, Reply { workspace_id: "ws".into(), icon: None, result: Ok(()) }));
        assert!(icon_of(&s, "ws").is_none(), "automatic removes the entry, letter and all");
    }
}

/// Runtime proof: a real Rune `Runtime` presses the picker's own controls and a loopback fixture asserts the
/// exact route, method and body `awui-client` sent for a save and for "Use automatic".
#[cfg(test)]
mod runtime_tests {
    use super::*;
    use serde_json::{Value, json};
    use std::io::Write;
    use std::net::{TcpListener, TcpStream};
    use std::time::Duration;

    fn listener() -> (TcpListener, String) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        (listener, format!("http://{addr}"))
    }

    fn accept(listener: &TcpListener) -> (TcpStream, String) {
        let (mut socket, _) = listener.accept().unwrap();
        let request = crate::tests::request(&mut socket);
        (socket, request)
    }

    fn reply(socket: &mut TcpStream, body: &Value) {
        let text = body.to_string();
        write!(socket, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}", text.len()).unwrap();
    }

    fn body_of(request: &str) -> Value {
        serde_json::from_str(request.split("\r\n\r\n").nth(1).unwrap_or("")).unwrap_or_else(|error| panic!("a JSON body: {error}\n{request}"))
    }

    fn wait(rt: &mut rune::Runtime<State>, ready: impl Fn(&State) -> bool) {
        for step in 0..3000 {
            if ready(&rt.state) {
                return;
            }
            rt.frame(step as f64 / 60.0);
            std::thread::sleep(Duration::from_millis(1));
        }
        panic!("the worker's answer did not land");
    }

    fn dialog_state(base: String, icon: Value) -> State {
        let mut s = State::new();
        s.prefs = crate::prefs::Prefs::memory();
        let workspace = awui_client::Workspace { id: "ws".into(), name: "awui".into(), path: "/projects/awui".into(), direnv: None };
        s.sessions.workspaces = vec![workspace.clone()];
        s.sessions.icons.insert("ws".into(), icon);
        s.project_icon.base = Some(base);
        s.project_icon.open = true;
        s.project_icon.workspace = Some(workspace.clone());
        s.project_icon.icon = icon_of(&s, "ws");
        s
    }

    #[test]
    fn picking_a_glyph_and_a_hue_saves_exactly_that_pick() {
        let (listener, base) = listener();
        let server = std::thread::spawn(move || {
            let (mut socket, request) = accept(&listener);
            assert!(request.starts_with("PUT /api/workspaces/ws/icon HTTP/1.1\r\n"), "{request}");
            assert_eq!(body_of(&request), json!({ "glyph": "flask", "hue": 3 }), "only the fields the pick sets travel");
            reply(&mut socket, &json!({ "icon": { "kind": "nix", "pick": { "glyph": "flask", "hue": 3 } }, "pick": { "glyph": "flask", "hue": 3 } }));
        });
        let s = dialog_state(base, json!({ "kind": "nix" }));
        let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
        rt.poll = Some(crate::poll);
        rt.frame(0.0);
        assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("project-icon-glyph-flask")), "every glyph is a radio");
        assert!(rt.elements().iter().any(|e| e.label.as_deref() == Some("Automatic colour")), "the automatic swatch is there");
        rt.click("project-icon-glyph-flask");
        rt.frame(0.0);
        rt.click("project-icon-hue-3");
        rt.frame(0.0);
        assert_eq!(rt.state.project_icon.glyph.as_deref(), Some("flask"));
        assert_eq!(rt.state.project_icon.hue, Some(3));
        rt.click("project-icon-save");
        wait(&mut rt, |s| !s.project_icon.open);
        assert_eq!(
            icon_of(&rt.state, "ws").and_then(|icon| icon.pick),
            Some(ProjectIconPick { glyph: Some("flask".into()), hue: Some(3), ..Default::default() }),
            "the saved pick is laid over the overview at once"
        );
        server.join().unwrap();
    }

    #[test]
    fn use_automatic_deletes_the_pick_and_the_badge_falls_back() {
        let (listener, base) = listener();
        let server = std::thread::spawn(move || {
            let (mut socket, request) = accept(&listener);
            assert!(request.starts_with("DELETE /api/workspaces/ws/icon HTTP/1.1\r\n"), "{request}");
            reply(&mut socket, &json!({ "icon": { "kind": "braces" } }));
        });
        let mut s = dialog_state(base, json!({ "kind": "braces", "pick": { "text": "Aa", "hue": 5 } }));
        s.project_icon.glyph = None;
        s.project_icon.text = TextEdit::new("Aa");
        s.project_icon.hue = Some(5);
        let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
        rt.poll = Some(crate::poll);
        rt.frame(0.0);
        rt.click("project-icon-automatic");
        wait(&mut rt, |s| !s.project_icon.open);
        let icon = icon_of(&rt.state, "ws").expect("the folded icon remains");
        assert_eq!(icon.pick, None, "automatic drops the pick");
        assert_eq!(badge_face(Some(&icon)), BadgeFace::Glyph("braces".into()), "the detected glyph is the badge again");
        server.join().unwrap();
    }

    #[test]
    fn project_icon_dialog_matches_web_geometry_and_right_aligned_actions() {
        let mut s = dialog_state("http://127.0.0.1:1".into(), json!({ "kind": "nix", "pick": { "glyph": "flask", "hue": 3 } }));
        s.project_icon.glyph = Some("flask".into());
        s.project_icon.hue = Some(3);
        let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
        for _ in 0..4 { rt.frame(1.0 / 60.0); }
        let find = |rt: &rune::Runtime<State>, key: &str| rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("missing {key}"));
        let room = find(&rt, "project-icon-room");
        let close = find(&rt, "project-icon-close");
        let input = find(&rt, "project-icon-text");
        let auto = find(&rt, "project-icon-automatic");
        let save = find(&rt, "project-icon-save");
        assert!((room.rect[2] - 480.0).abs() <= 1.0, "room width {} vs web 480", room.rect[2]);
        assert!((close.rect[0] + close.rect[2] - (room.rect[0] + room.rect[2] - 18.0)).abs() <= 1.0, "close right inset vs 18");
        assert!((input.rect[2] - 88.0).abs() <= 2.0 && (input.rect[3] - 41.0).abs() <= 2.0, "input {:?} vs web 88x41", input.rect);
        assert!((auto.rect[3] - 34.0).abs() <= 1.0 && (save.rect[3] - 34.0).abs() <= 1.0, "action heights {} / {} vs web 34", auto.rect[3], save.rect[3]);
        assert!((save.rect[0] - (auto.rect[0] + auto.rect[2]) - 8.0).abs() <= 1.5, "Use automatic sits 8px left of Save, right-aligned (auto={:?}, save={:?})", auto.rect, save.rect);
        assert!((save.rect[0] + save.rect[2] - (room.rect[0] + room.rect[2] - 18.0)).abs() <= 1.0, "Save right inset vs 18");
    }
}
