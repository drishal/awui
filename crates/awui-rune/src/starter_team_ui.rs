//! "Set up a starter team" (`StarterTeamDialog.tsx`): a chief of staff on the Awui
//! harness, up to three specialists on installed editing harnesses, and the room
//! named "Team" they share. The seats and bot bodies come from
//! `awui_view::starter_team`; creation writes through `POST /api/bots` then
//! `POST /api/rooms`, and a failure part-way removes the bots already made.

use std::collections::BTreeMap;
use std::sync::mpsc::Receiver;

use rune::{El, TextEdit, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize};
use awui_view::starter_team::{
    MAX_SPECIALISTS, SPECIALIST_ROLES, STARTER_CHIEF_HARNESS, STARTER_CHIEF_NAME, STARTER_ROOM_NAME, SpecialistSeat,
    default_seats, editing_harnesses, next_role, seat_words, starter_plan,
};

use crate::dialog;
use crate::theme;
use crate::ui::{icon_button, icons};
use crate::State;

enum Reply {
    Models { seq: u64, value: Result<BTreeMap<String, Vec<(String, String)>>, String> },
    Created { seq: u64, value: Result<(String, Vec<String>), String> },
}

/// The dialog's draft: the chief's model, the specialist seats, and the room's project.
pub struct StarterTeamState {
    pub open: bool,
    pub chief_model: Option<String>,
    pub seats: Vec<SpecialistSeat>,
    /// One permission-mode draft per seat, in seat order.
    pub permissions: Vec<TextEdit>,
    pub workspace_id: String,
    pub models: BTreeMap<String, Vec<(String, String)>>,
    pub error: Option<String>,
    pub models_error: Option<String>,
    pub busy: bool,
    rx: Option<Receiver<Reply>>,
    seq: u64,
}

impl Default for StarterTeamState {
    fn default() -> Self {
        Self { open: false, chief_model: None, seats: Vec::new(), permissions: Vec::new(), workspace_id: String::new(), models: BTreeMap::new(), error: None, models_error: None, busy: false, rx: None, seq: 0 }
    }
}

fn role_name(role: &str) -> String {
    match role {
        "researcher" => "Researcher".into(),
        "implementer" => "Implementer".into(),
        "critic" => "Reviewer".into(),
        other => other.to_string(),
    }
}

fn client(s: &State) -> Option<awui_client::Client> {
    s.base.clone().and_then(|base| awui_client::Client::new(&base).ok())
}

/// Open the dialog on the suggested seats, and read each needed harness's models.
pub fn open(s: &mut State) {
    let seq = s.starter.seq.wrapping_add(1);
    let seats = default_seats(&s.team.harnesses);
    let permissions = seats.iter().map(|seat| TextEdit::new(seat.permission_mode.as_deref().unwrap_or_default())).collect();
    let workspace_id = s.start.workspace.as_ref().map(|workspace| workspace.id.clone())
        .or_else(|| s.sessions.workspaces.first().map(|workspace| workspace.id.clone()))
        .unwrap_or_default();
    s.starter = StarterTeamState { open: true, seats, permissions, workspace_id, seq, ..Default::default() };
    load_models(s);
}

/// Read the chief harness's and the seats' model catalogs (once per harness), as the web does.
fn load_models(s: &mut State) {
    let Some(client) = client(s) else { return };
    let workspace_id = s.starter.workspace_id.clone();
    if workspace_id.is_empty() { return; }
    let mut ids = vec![STARTER_CHIEF_HARNESS.to_string()];
    for seat in &s.starter.seats {
        if !ids.contains(&seat.harness_id) { ids.push(seat.harness_id.clone()); }
    }
    s.starter.seq = s.starter.seq.wrapping_add(1);
    let seq = s.starter.seq;
    let (tx, rx) = std::sync::mpsc::channel();
    s.starter.rx = Some(rx);
    std::thread::spawn(move || {
        let mut models = BTreeMap::new();
        let mut error = None;
        for id in &ids {
            match client.harness_models_raw(id, &workspace_id) {
                Ok(value) => {
                    let list = value["models"].as_array().map_or_else(Vec::new, |rows| rows.iter().filter_map(|model| {
                        let key = model["key"].as_str()?;
                        Some((key.to_string(), model["name"].as_str().unwrap_or(key).to_string()))
                    }).collect());
                    models.insert(id.clone(), list);
                }
                Err(e) => error = Some(e.to_string()),
            }
        }
        let _ = tx.send(Reply::Models { seq, value: if models.is_empty() && error.is_some() { Err(error.unwrap()) } else { Ok(models) } });
    });
}

/// Land a worker reply. Returns true when anything settled this frame.
pub fn poll(s: &mut State, tx: &mut rune::Tx) -> bool {
    let Some(rx) = &s.starter.rx else { return false };
    let Ok(reply) = rx.try_recv() else {
        tx.wake_after(std::time::Duration::from_millis(16));
        return false;
    };
    s.starter.rx = None;
    match reply {
        Reply::Models { seq, value } if seq == s.starter.seq && s.starter.open => match value {
            Ok(models) => { s.starter.models = models; s.starter.models_error = None; }
            Err(error) => s.starter.models_error = Some(error),
        },
        Reply::Created { seq, value } if seq == s.starter.seq => {
            s.starter.busy = false;
            match value {
                Ok((room_id, _bot_ids)) => {
                    s.starter.open = false;
                    crate::team_ui::refresh(s);
                    crate::room_ui::open(s, &room_id);
                }
                Err(error) => s.starter.error = Some(error),
            }
        }
        _ => {}
    }
    true
}

fn drop_seat(s: &mut State, index: usize) {
    if index < s.starter.seats.len() {
        s.starter.seats.remove(index);
        if index < s.starter.permissions.len() { s.starter.permissions.remove(index); }
    }
}

fn add_seat(s: &mut State) {
    let Some(role) = next_role(&s.starter.seats) else { return };
    let editing = editing_harnesses(&s.team.harnesses);
    let Some(harness) = editing.first() else { return };
    let unused = editing.iter().find(|harness| !s.starter.seats.iter().any(|seat| seat.harness_id == harness.id)).unwrap_or(harness);
    s.starter.seats.push(SpecialistSeat { role, harness_id: unused.id.clone(), model: None, permission_mode: None });
    s.starter.permissions.push(TextEdit::new(""));
    load_models(s);
}

fn choose_harness(s: &mut State, index: usize, harness_id: &str) {
    if let Some(seat) = s.starter.seats.get_mut(index) {
        seat.harness_id = harness_id.to_string();
        seat.model = None;
        seat.permission_mode = None;
    }
    if let Some(draft) = s.starter.permissions.get_mut(index) { *draft = TextEdit::new(""); }
    load_models(s);
}

/// Create the plan's bots, then its room; a half-made template is taken back.
pub fn create(s: &mut State) {
    if s.starter.busy { return; }
    let chief = s.team.harnesses.iter().find(|harness| harness.id == STARTER_CHIEF_HARNESS);
    if s.starter.workspace_id.is_empty() || chief.is_none() { return; }
    let Some(client) = client(s) else { s.starter.error = Some("A starter team needs a running server.".into()); return };
    let mut seats = s.starter.seats.clone();
    for (seat, draft) in seats.iter_mut().zip(s.starter.permissions.iter()) {
        let mode = draft.text.trim();
        seat.permission_mode = (!mode.is_empty()).then(|| mode.to_string());
    }
    let plan = starter_plan(s.starter.chief_model.as_deref(), &seats);
    let workspace_id = s.starter.workspace_id.clone();
    let seq = s.starter.seq;
    let (tx, rx) = std::sync::mpsc::channel();
    s.starter.rx = Some(rx);
    s.starter.busy = true;
    s.starter.error = None;
    std::thread::spawn(move || {
        let mut made: Vec<String> = Vec::new();
        let attempt: Result<(String, Vec<String>), String> = (|| {
            for bot in &plan.bots {
                let mut body = serde_json::json!({
                    "name": bot.name, "harnessId": bot.harness_id, "model": bot.model,
                    "permissionMode": bot.permission_mode, "role": bot.role, "instructions": bot.instructions,
                });
                if bot.dispatcher == Some(true) { body["dispatcher"] = serde_json::json!(true); }
                let saved = client.create_bot(body).map_err(|e| e.to_string())?;
                made.push(saved["id"].as_str().unwrap_or_default().to_string());
            }
            let members: Vec<serde_json::Value> = plan.bots.iter().zip(made.iter()).enumerate().map(|(rank, (bot, id))| {
                serde_json::json!({"botId": id, "handle": bot.handle, "rank": rank, "canLead": true, "consultable": true, "consultants": []})
            }).collect();
            let chief = made.first().cloned().unwrap_or_default();
            let snapshot = client.create_room(&serde_json::json!({
                "name": plan.room_name, "topic": null, "workspaceId": workspace_id, "members": members, "leadBotId": chief,
            })).map_err(|e| e.to_string())?;
            Ok((snapshot["room"]["id"].as_str().unwrap_or_default().to_string(), made.clone()))
        })();
        let value = match attempt {
            Ok(done) => Ok(done),
            Err(error) => {
                let count = made.len();
                for id in &made { let _ = client.delete_bot(id); }
                let cleaned = if count == 0 { String::new() } else { format!(" — the {count} bot{} already made {} removed", if count == 1 { "" } else { "s" }, if count == 1 { "was" } else { "were" }) };
                Err(format!("{error}{cleaned}"))
            }
        };
        let _ = tx.send(Reply::Created { seq, value });
    });
}

pub fn close(s: &mut State) {
    s.starter.open = false;
}

fn small_button(s: &State, key: String, label: &str, variant: ButtonVariant, disabled: bool, act: impl Fn(&mut State) + 'static) -> El {
    Button::new(label.to_string()).variant(variant).control_size(ControlSize::Small).disabled(disabled).on_press(act).build(&s.kit).key(key)
}

fn chip(s: &State, key: String, label: String, selected: bool, disabled: bool, act: impl Fn(&mut State) + 'static) -> El {
    let t = &s.theme;
    let mut row_el = row().key(key.clone()).min_h(30.0).px(10.0).gap(6.0).radius(8.0).center_y().role("button").label(label.clone()).focusable(true).checked(selected)
        .fill(if selected { t.accent.alpha(0.14) } else { rune::Color::TRANSPARENT }).hover(t.hover()).opacity(if disabled { 0.45 } else { 1.0 })
        .child(text(label.to_string()).font(theme::label()).color(if selected { t.accent } else { t.text_2 }));
    if !disabled { row_el = row_el.on_press(act).press_scale(theme::PILL_PRESS).press_motion(theme::PRESS_DOWN, theme::PRESS_UP); }
    crate::ripple::on(row_el, &key, 8.0, t.text, 0.14)
}

fn model_choices(s: &State, prefix: &str, harness_id: &str, current: &Option<String>, set: impl Fn(&mut State, Option<String>) + Clone + 'static) -> El {
    let t = &s.theme;
    let mut out = col().key(format!("{prefix}-models")).w_full().gap(2.0)
        .child(text("Model").font(theme::label()).color(t.muted))
        .child(text("Picked from the harness's own list; the first choice is the harness default.").font(theme::label()).color(t.muted).wrap());
    let set_default = set.clone();
    out = out.child(dialog::choice(s, format!("{prefix}-model-default"), "Harness default", "The harness's own default model.", current.is_none(), false, move |s: &mut State| set_default(s, None)));
    if let Some(models) = s.starter.models.get(harness_id) {
        for (key, name) in models.iter().take(8) {
            let selected = current.as_deref() == Some(key.as_str());
            let (key_owned, set_owned) = (key.clone(), set.clone());
            out = out.child(dialog::choice(s, format!("{prefix}-model-{key}"), name, key, selected, false, move |s: &mut State| set_owned(s, Some(key_owned.clone()))));
        }
    }
    let _ = t;
    out
}

fn permission_input(s: &State, index: usize) -> El {
    let t = &s.theme;
    let role = s.starter.seats.get(index).map(|seat| role_name(&seat.role)).unwrap_or_default();
    let draft = &s.starter.permissions[index];
    // A single-line field at the normal control height, centred in its box (the
    // kit box pinned to 36 pt, as the bot memory fields draw theirs).
    let mut input = rune_kit::TextInput::new(draft).plain().label(format!("Permission mode for {role}")).width(None).height(36.0).placeholder("Harness default".to_string())
        .on_edit(move |s: &mut State| &mut s.starter.permissions[index]).build(&s.kit);
    input = input.key(format!("starter-permission-{index}"));
    col().key(format!("starter-permission-row-{index}")).w_full().gap(4.0)
        .child(text("Permission mode").font(theme::label()).color(t.muted))
        .child(text("The harness's own mode id, checked when the bot runs.").font(theme::label()).color(t.muted).wrap())
        .child(row().w_full().h(36.0).px(10.0).radius(8.0).center_y().fill(t.hover()).border(1.0, t.hairline()).child(input))
}

/// The starter-team dialog, or `None` while closed. The body carries the header's
/// 20 px side inset and a 12 px top inset (the shared dialog shell pattern).
pub fn dialog(s: &State, window: (f32, f32)) -> Option<El> {
    if !s.starter.open { return None; }
    let t = &s.theme;
    let busy = s.starter.busy;
    let chief = s.team.harnesses.iter().find(|harness| harness.id == STARTER_CHIEF_HARNESS);
    let editing = editing_harnesses(&s.team.harnesses);
    let mut body = col().key("starter-body").w_full().px(18.0).pt(4.0).pb(18.0).gap(14.0);

    // The chief's card.
    let chief_words = awui_view::team::capability_words(chief, None).unwrap_or_else(|| "not installed".into());
    let chief_name = chief.map_or_else(|| "Awui".to_string(), |harness| harness.display_name.clone());
    let mut chief_card = col().key("starter-chief").w_full().gap(10.0).px(12.0).py(12.0).radius(10.0).fill(t.card()).border(1.0, t.hairline())
        .child(col().w_full().gap(2.0)
            .child(text(STARTER_CHIEF_NAME).font(theme::small()).color(t.text))
            .child(text("It leads the team, and every message with no @mention goes to it.").font(theme::label()).color(t.muted).wrap())
            .child(text(format!("{chief_name} · {chief_words}")).font(theme::label()).color(t.text_2)));
    chief_card = chief_card.child(model_choices(s, "starter-chief", STARTER_CHIEF_HARNESS, &s.starter.chief_model, |s: &mut State, model: Option<String>| {
        s.starter.chief_model = model;
    }));
    body = body.child(chief_card);

    // The specialists.
    body = body.child(col().key("starter-specialists").w_full().gap(10.0)
        .child(text("Specialists").font(theme::label()).color(t.text_2))
        .child(text("Up to three, each on any installed harness that can edit. These are suggestions: change the harness, model, or permission mode, or drop a row.").font(theme::label()).color(t.muted).wrap()));
    if s.starter.seats.is_empty() {
        body = body.child(text("None: this team is the chief alone.").font(theme::label()).color(t.muted));
    }
    for (index, seat) in s.starter.seats.iter().enumerate() {
        let name = role_name(&seat.role);
        let words = seat_words(seat, &s.team.harnesses).unwrap_or_else(|| "No harness chosen".into());
        let mut card = col().key(format!("starter-seat-{index}")).w_full().gap(10.0).px(12.0).py(12.0).radius(10.0).fill(t.card()).border(1.0, t.hairline());
        let head_text = col().gap(2.0).grow(1.0).min_w(0.0)
            .child(text(name.clone()).font(theme::small()).color(t.text))
            .child(text(words).font(theme::label()).color(t.muted).wrap());
        let mut head = row().key(format!("starter-seat-head-{index}")).w_full().gap(8.0).center_y().child(head_text);
        let mut presets = row().key(format!("starter-roles-{index}")).gap(6.0).center_y();
        for role in SPECIALIST_ROLES {
            let taken = role != seat.role && s.starter.seats.iter().any(|other| other.role == role);
            let selected = seat.role == role;
            let (from, to) = (seat.role.clone(), role.to_string());
            presets = presets.child(chip(s, format!("starter-role-{index}-{role}"), role.to_string(), selected, taken, move |s: &mut State| {
                if let Some(seat) = s.starter.seats.iter_mut().find(|seat| seat.role == from) { seat.role = to.clone(); }
            }));
        }
        let drop_label = format!("Drop {name}");
        let drop_button = icon_button(format!("starter-drop-{index}"), icons::X, &drop_label, t.muted, t).size(24.0, 24.0).on_press(move |s: &mut State| drop_seat(s, index));
        // At phone width the role chips stack under the seat's words instead of
        // squeezing them into a narrow column beside the chips.
        head = if window.0 < 520.0 {
            col().key(format!("starter-seat-head-stack-{index}")).w_full().gap(8.0)
                .child(row().w_full().gap(8.0).center_y().child(col().gap(2.0).grow(1.0).min_w(0.0).child(text(name.clone()).font(theme::small()).color(t.text)).child(text(seat_words(seat, &s.team.harnesses).unwrap_or_else(|| "No harness chosen".into())).font(theme::label()).color(t.muted).wrap())).child(drop_button))
                .child(presets)
        } else {
            head.child(presets).child(drop_button)
        };
        card = card.child(head);
        // Harness chips over the installed editing harnesses.
        let mut harness_row = row().key(format!("starter-harnesses-{index}")).w_full().gap(6.0).wrap().center_y();
        for harness in &editing {
            let selected = harness.id == seat.harness_id;
            let (harness_id, at) = (harness.id.clone(), index);
            harness_row = harness_row.child(chip(s, format!("starter-harness-{index}-{}", harness.id), harness.display_name.clone(), selected, false, move |s: &mut State| choose_harness(s, at, &harness_id)));
        }
        card = card.child(col().gap(4.0).child(text("Harness").font(theme::label()).color(t.muted)).child(text("The agent that runs this bot.").font(theme::label()).color(t.muted).wrap()).child(harness_row));
        card = card.child(model_choices(s, &format!("starter-seat-{index}"), &seat.harness_id, &seat.model, move |s: &mut State, model: Option<String>| {
            if let Some(seat) = s.starter.seats.get_mut(index) { seat.model = model; }
        }));
        if s.team.harnesses.iter().find(|harness| harness.id == seat.harness_id).is_some_and(|harness| harness.capabilities.supports_permission_mode) {
            card = card.child(permission_input(s, index));
        }
        body = body.child(card);
    }
    if next_role(&s.starter.seats).is_some() && s.starter.seats.len() < MAX_SPECIALISTS && !editing.is_empty() {
        body = body.child(row().key("starter-add").w_full().child(small_button(s, "starter-add-specialist".into(), "Add specialist", ButtonVariant::Ghost, busy, add_seat)));
    }
    if editing.is_empty() {
        body = body.child(text("No harness that can edit is installed, so this team starts with the chief alone.").font(theme::label()).color(t.muted).wrap());
    }

    // The room and its project.
    let mut room_card = col().key("starter-room").w_full().gap(10.0).px(12.0).py(12.0).radius(10.0).fill(t.card()).border(1.0, t.hairline())
        .child(col().gap(2.0).child(text("Room").font(theme::label()).color(t.muted)).child(text("The team's room: it opens with the chief as its lead and the specialists as members.").font(theme::label()).color(t.muted).wrap()).child(text(STARTER_ROOM_NAME).font(theme::small()).color(t.text_2)));
    let project_desc = if s.sessions.workspaces.is_empty() { "Open a project first: a room runs its bots in one." } else { "The folder the room's bots work in." };
    room_card = room_card.child(col().gap(4.0).child(text("Project").font(theme::label()).color(t.muted)).child(text(project_desc).font(theme::label()).color(t.muted).wrap()));
    let mut projects = row().key("starter-projects").w_full().gap(6.0).wrap().center_y();
    for workspace in &s.sessions.workspaces {
        let selected = workspace.id == s.starter.workspace_id;
        let id = workspace.id.clone();
        projects = projects.child(chip(s, format!("starter-project-{}", workspace.id), workspace.name.clone(), selected, false, move |s: &mut State| {
            // A different project lists different models: re-read for it.
            if s.starter.workspace_id != id {
                s.starter.workspace_id = id.clone();
                s.starter.models.clear();
                crate::starter_team_ui::load_models(s);
            }
        }));
    }
    room_card = room_card.child(projects);
    body = body.child(room_card);

    if let Some(error) = &s.starter.models_error {
        body = body.child(text(error.clone()).font(theme::label()).color(t.muted).wrap());
    }
    if chief.is_none() {
        body = body.child(text("The Awui harness is not installed, so its chief of staff cannot be made.").font(theme::small()).color(t.danger).wrap());
    }
    if let Some(error) = &s.starter.error {
        body = body.child(text(error.clone()).font(theme::small()).color(t.danger).wrap());
    }
    let can_create = !s.starter.workspace_id.is_empty() && chief.is_some() && !busy;
    body = body.child(row().key("starter-actions").w_full().gap(8.0).center_y()
        .child(el().grow(1.0))
        .child(small_button(s, "starter-cancel".into(), "Cancel", ButtonVariant::Ghost, busy, close))
        .child(small_button(s, "starter-create".into(), if busy { "Creating…" } else { "Create starter team" }, ButtonVariant::Contrast, !can_create, create)));
    Some(dialog::web_shell(s, "starter-team", "Set up a starter team", 620.0, window, close, body))
}
