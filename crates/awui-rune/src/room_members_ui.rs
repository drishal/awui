//! The room's members drawer (`RoomMembers.tsx`): the lead picker, every
//! membership with its rank, handle, enable/lead/consultable switches and
//! consultation allowlist, add/remove/reset, and the edit-profile link. Every
//! mutation goes through the typed room-member calls and returns a fresh room
//! snapshot; a refusal is said inside the drawer. Membership edits wait while
//! a turn runs, as the web's drawer does.

use std::collections::{BTreeMap, HashSet};

use rune::{Color, El, TextEdit, Transition, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize};

use crate::State;
use crate::theme::{self, Theme};
use crate::team_ui::{RoomReply, set_lead};
use crate::ui::{icon, icon_button, icons};

/// The drawer's own drafts. Handle drafts are seeded from the room whenever a
/// fresh snapshot lands (`seed_handles`), so a row never edits stale text.
#[derive(Default, Clone)]
pub struct RoomMembersState {
    pub handles: BTreeMap<String, TextEdit>,
    pub adding: bool,
    pub add_bot: String,
    pub add_handle: TextEdit,
    pub consults_open: HashSet<String>,
    pub notice: Option<String>,
    pub confirm_remove: Option<String>,
    pub confirm_reset: Option<String>,
    /// The in-flight edit was an add: a success closes the add form.
    pub close_add_on_reply: bool,
}

fn value<'a>(value: &'a serde_json::Value, key: &str) -> &'a str { value.get(key).and_then(serde_json::Value::as_str).unwrap_or("") }

/// The handle rule (`BOARD_HANDLE_PATTERN`, trimmed): the web rejects both a
/// malformed handle and one carrying surrounding spaces.
pub fn handle_valid(handle: &str) -> bool {
    handle == handle.trim() && !handle.is_empty() && handle.len() <= 32
        && handle.chars().enumerate().all(|(i, ch)| {
            if i == 0 { ch.is_ascii_alphanumeric() } else { ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-') }
        })
}

/// Members in rank order, then id (the web's `byRank`).
pub fn ordered_members(room: &serde_json::Value) -> Vec<serde_json::Value> {
    let mut members: Vec<serde_json::Value> = room["members"].as_array().cloned().unwrap_or_default();
    members.sort_by(|a, b| {
        let rank = |m: &serde_json::Value| m["rank"].as_f64().unwrap_or(0.0) as i64;
        rank(a).cmp(&rank(b)).then_with(|| value(a, "id").cmp(value(b, "id")))
    });
    members
}

/// Seed every member's handle draft from the room, dropping removed members.
pub fn seed_handles(s: &mut State) {
    let Some(room) = s.room_ui.state.as_ref() else { return };
    let members = ordered_members(&room.room);
    s.room_ui.members.handles.retain(|id, _| members.iter().any(|member| value(member, "id") == id.as_str()));
    for member in &members {
        let id = value(member, "id").to_string();
        s.room_ui.members.handles.entry(id).or_insert_with(|| TextEdit::new(value(member, "handle")));
    }
}

/// After a fresh snapshot lands: reseed the drafts and clear the drawer's
/// one-shot states (its notice, confirmations, and a finished add form).
pub fn after_room(s: &mut State) {
    s.room_ui.members.notice = None;
    s.room_ui.members.confirm_remove = None;
    s.room_ui.members.confirm_reset = None;
    if s.room_ui.members.close_add_on_reply {
        s.room_ui.members.close_add_on_reply = false;
        s.room_ui.members.adding = false;
    }
    seed_handles(s);
}

/// Whether membership edits must wait: a turn is live (the web's `busy`).
fn turn_busy(s: &State) -> bool {
    s.room_ui.state.as_ref().is_some_and(|room| awui_view::room_state::is_live_turn(room.active_turn.as_ref()))
}

fn room_id(s: &State) -> String { s.room_id() }

/// One membership mutation, then a fresh snapshot (the `set_lead` shape).
/// `after` runs the thread's own calls beyond the first patch (rank moves).
fn send(s: &mut State, work: impl FnOnce(&awui_client::Client, &str) -> Result<serde_json::Value, String> + Send + 'static) {
    let Some(base) = s.base.clone() else {
        s.room_ui.members.notice = Some("The roster preview is read-only.".into());
        return;
    };
    if s.room_ui.busy.is_some() { return; }
    s.room_ui.busy = Some("member");
    let seq = s.room_seq;
    let id = room_id(s);
    let (tx, rx) = std::sync::mpsc::channel();
    s.room_rx = Some(rx);
    std::thread::spawn(move || {
        let value = (|| {
            let client = awui_client::Client::new(&base).map_err(|e| e.to_string())?;
            work(&client, &id)?;
            client.room(&id).map_err(|e| e.to_string())
        })();
        let _ = tx.send(RoomReply::RoomEdited { seq, value });
    });
}

fn patch(s: &mut State, member_id: String, body: serde_json::Value) {
    send(s, move |client, room| client.patch_member(room, &member_id, &body).map_err(|e| e.to_string()));
}

fn set_switch(s: &mut State, member_id: &str, field: &'static str, on: bool) {
    patch(s, member_id.to_string(), serde_json::json!({field: on}));
}

/// Move a member one rank step, renumbering every changed position in order
/// (the web's `move`): sequential patches, then the fresh snapshot.
pub fn move_member(s: &mut State, member_id: &str, dir: i32) {
    let Some(room) = s.room_ui.state.clone() else { return };
    let mut ordered = ordered_members(&room.room);
    let Some(at) = ordered.iter().position(|member| value(member, "id") == member_id) else { return };
    let to = at as i32 + dir;
    if to < 0 || to as usize >= ordered.len() { return; }
    ordered.swap(at, to as usize);
    let changes: Vec<(String, i64)> = ordered.iter().enumerate()
        .filter(|(i, member)| member["rank"].as_f64().unwrap_or(0.0) as i64 != *i as i64)
        .map(|(i, member)| (value(member, "id").to_string(), i as i64)).collect();
    send(s, move |client, room| {
        let mut latest = serde_json::Value::Null;
        for (id, rank) in &changes {
            latest = client.patch_member(room, id, &serde_json::json!({"rank": rank})).map_err(|e| e.to_string())?;
        }
        Ok(latest)
    });
}

/// Commit a member's handle draft (Enter, or its Save button): a valid, changed
/// handle patches the member; anything else is the server's own refusal to show.
pub fn commit_handle(s: &mut State, member_id: &str) {
    let Some(room) = s.room_ui.state.clone() else { return };
    let Some(member) = ordered_members(&room.room).into_iter().find(|member| value(member, "id") == member_id) else { return };
    let draft = s.room_ui.members.handles.get(member_id).map_or_else(|| value(&member, "handle").to_string(), |edit| edit.text.clone());
    if draft == value(&member, "handle") { return; }
    if !handle_valid(&draft) {
        s.room_ui.members.notice = Some("1–32 letters, digits, _ or -, starting with a letter or digit.".into());
        return;
    }
    patch(s, member_id.to_string(), serde_json::json!({"handle": draft}));
}

/// Toggle one consultation allowlist entry (`consultants` on the member).
pub fn toggle_consultant(s: &mut State, member: &serde_json::Value, other_id: &str) {
    let id = value(member, "id").to_string();
    let mut consultants: Vec<String> = member["consultants"].as_array().map_or_else(Vec::new, |list| list.iter().filter_map(|c| c.as_str().map(str::to_string)).collect());
    if let Some(at) = consultants.iter().position(|c| c == other_id) { consultants.remove(at); } else { consultants.push(other_id.to_string()); }
    patch(s, id, serde_json::json!({"consultants": consultants}));
}

/// Add the chosen bot to the room (the web's `AddMember` submit): the next rank,
/// leadable and consultable, consulting nobody yet.
pub fn add_member(s: &mut State) {
    let Some(room) = s.room_ui.state.clone() else { return };
    let bot_id = s.room_ui.members.add_bot.clone();
    let handle = s.room_ui.members.add_handle.text.clone();
    if bot_id.is_empty() || !handle_valid(&handle) { return; }
    let members = ordered_members(&room.room);
    if members.iter().any(|member| value(member, "handle").eq_ignore_ascii_case(&handle)) {
        s.room_ui.members.notice = Some(format!("Another member already uses @{handle}."));
        return;
    }
    let rank = members.iter().map(|member| member["rank"].as_f64().unwrap_or(0.0) as i64 + 1).max().unwrap_or(0);
    s.room_ui.members.close_add_on_reply = true;
    send(s, move |client, room| {
        client.add_member(room, &serde_json::json!({"botId": bot_id, "handle": handle, "rank": rank, "canLead": true, "consultable": true, "consultants": []})).map_err(|e| e.to_string())
    });
}

fn small_button(s: &State, key: &str, label: &str, slot_w: f32, disabled: bool, act: impl Fn(&mut State) + 'static) -> El {
    let button = Button::new(label.to_string()).variant(ButtonVariant::Outline).control_size(ControlSize::Small).disabled(disabled).on_press(act).build(&s.kit).key(key.to_string());
    el().key(format!("{key}-slot")).w(slot_w).h(28.0).center().child(button)
}

/// The lead picker's desc and chips: eligible members only (can lead, enabled),
/// as the web's Select offers.
fn lead_card(s: &State, members: &[serde_json::Value], busy: bool) -> El {
    let t = &s.theme;
    let lead_id = s.room_ui.state.as_ref().map_or("", |room| room.room["leadMemberId"].as_str().unwrap_or(""));
    let mut card = col().key("member-lead").w_full().gap(8.0).px(12.0).py(12.0).radius(10.0).fill(t.card()).border(1.0, t.hairline());
    card = card.child(text("Lead").font(theme::label()).color(t.text_2));
    let eligible: Vec<&serde_json::Value> = members.iter().filter(|member| member["canLead"].as_bool().unwrap_or(false) && member["enabled"].as_bool().unwrap_or(false)).collect();
    card = card.child(text(if eligible.is_empty() {
        "No enabled member can lead: turn on Can lead for one below."
    } else {
        "Answers every message with no @mention."
    }).font(theme::label()).color(t.muted).wrap());
    if !eligible.is_empty() {
        let mut chips = row().key("member-lead-choices").w_full().gap(6.0).wrap();
        for member in eligible {
            let id = value(member, "id").to_string();
            let selected = id == lead_id;
            let label = format!("{} (@{})", value(member, "name"), value(member, "handle"));
            chips = chips.child(row().key(format!("member-lead-{id}")).h(30.0).px(9.0).radius(8.0).center_y().role("button").label(format!("Make {} the lead", value(member, "name"))).focusable(true)
                .fill(if selected { t.accent.alpha(0.14) } else { Color::TRANSPARENT }).border(1.0, if selected { t.accent.alpha(0.5) } else { t.hairline() }).hover(t.hover()).opacity(if busy { 0.45 } else { 1.0 })
                .on_press(move |s: &mut State| if !busy { set_lead(s, id.clone()) })
                .child(text(label).font(theme::label()).color(if selected { t.accent } else { t.text_2 })));
        }
        card = card.child(chips);
    }
    card
}

fn pill(t: &Theme, key: &str, label: &str, ink: Color) -> El {
    row().key(key.to_string()).h(20.0).px(7.0).radius(10.0).center_y().fill(t.hover()).border(1.0, t.hairline()).child(text(label.to_string()).font(theme::label()).color(ink))
}

fn member_row(s: &State, member: &serde_json::Value, members: &[serde_json::Value], index: usize, busy: bool) -> El {
    let t = &s.theme;
    let id = value(member, "id").to_string();
    let bot_id = value(member, "botId").to_string();
    let name = value(member, "name").to_string();
    let enabled = member["enabled"].as_bool().unwrap_or(false);
    let can_lead = member["canLead"].as_bool().unwrap_or(false);
    let consultable = member["consultable"].as_bool().unwrap_or(false);
    let consultants: Vec<String> = member["consultants"].as_array().map_or_else(Vec::new, |list| list.iter().filter_map(|c| c.as_str().map(str::to_string)).collect());
    let is_lead = s.room_ui.state.as_ref().is_some_and(|room| room.room["leadMemberId"].as_str() == Some(id.as_str()));
    let draft = s.room_ui.members.handles.get(&id).map(|edit| edit.text.clone()).unwrap_or_else(|| value(member, "handle").to_string());
    let handle_dirty = draft != value(member, "handle");

    let mut card = col().key(format!("member-{id}")).w_full().gap(8.0).px(12.0).py(12.0).radius(10.0).fill(t.card()).border(1.0, t.hairline()).opacity(if enabled { 1.0 } else { 0.65 });

    // Head: identity left (web `room-member-head`), then its actions on their
    // own right-aligned row: a 300 px drawer cannot hold name, tags, model and
    // five actions on one line (DESIGN.md's narrow-width wrap).
    let mut ident = row().key(format!("member-head-{id}")).w_full().gap(8.0).center_y()
        .child(el().key(format!("member-dot-{id}")).size(8.0, 8.0).radius(4.0).fill(t.accent))
        .child(text(name.clone()).font(theme::heading()).color(t.text).truncate().min_w(0.0).shrink_by(0.0));
    if is_lead { ident = ident.child(pill(t, &format!("member-lead-tag-{id}"), "lead", t.accent)); }
    if !value(member, "role").is_empty() && !is_lead { ident = ident.child(text(value(member, "role").to_string()).font(theme::label()).color(t.muted).truncate().shrink_by(1.0)); }
    if !value(member, "harnessId").is_empty() { ident = ident.child(pill(t, &format!("member-harness-{id}"), value(member, "harnessId"), t.text_2)); }
    if !value(member, "model").is_empty() { ident = ident.child(text(value(member, "model").to_string()).font(theme::label()).color(t.muted).truncate().shrink_by(2.0)); }
    if !enabled { ident = ident.child(pill(t, &format!("member-disabled-tag-{id}"), "disabled", t.muted)); }
    let mut head = col().key(format!("member-headall-{id}")).w_full().gap(8.0).child(ident);
    let mut actions = row().key(format!("member-actions-{id}")).w_full().gap(6.0).center_y().justify_end();
    let up_id = id.clone();
    let down_id = id.clone();
    actions = actions.child(icon_button(format!("member-up-{id}"), icons::CHEVRON_UP, &format!("Move {name} up"), t.muted, t).size(24.0, 24.0).opacity(if busy || index == 0 { 0.4 } else { 1.0 }).on_press(move |s: &mut State| { if !turn_busy(s) { move_member(s, &up_id, -1) } }));
    actions = actions.child(icon_button(format!("member-down-{id}"), icons::CHEVRON_DOWN, &format!("Move {name} down"), t.muted, t).size(24.0, 24.0).opacity(if busy || index + 1 == members.len() { 0.4 } else { 1.0 }).on_press(move |s: &mut State| { if !turn_busy(s) { move_member(s, &down_id, 1) } }));
    let profile_bot = bot_id.clone();
    actions = actions.child(small_button(s, &format!("member-profile-{id}"), "Profile", 64.0, busy, move |s: &mut State| crate::team_ui::open_bot_editor(s, Some(&profile_bot))));
    if s.room_ui.members.confirm_reset.as_deref() == Some(id.as_str()) {
        let reset_id = id.clone();
        actions = actions.child(small_button(s, &format!("member-reset-confirm-{id}"), "New session?", 92.0, busy, move |s: &mut State| {
            s.room_ui.members.confirm_reset = None;
            let rid = reset_id.clone();
            send(s, move |client, room| client.reset_member(room, &rid).map_err(|e| e.to_string()));
        }));
    } else {
        let reset_id = id.clone();
        actions = actions.child(icon_button(format!("member-reset-{id}"), icons::REFRESH, &format!("Reset {name}'s session"), t.muted, t).size(24.0, 24.0).opacity(if busy { 0.4 } else { 1.0 }).on_press(move |s: &mut State| { if !turn_busy(s) { s.room_ui.members.confirm_reset = Some(reset_id.clone()); } }));
    }
    if s.room_ui.members.confirm_remove.as_deref() == Some(id.as_str()) {
        let remove_id = id.clone();
        actions = actions.child(small_button(s, &format!("member-remove-confirm-{id}"), "Remove?", 76.0, busy, move |s: &mut State| {
            s.room_ui.members.confirm_remove = None;
            let rid = remove_id.clone();
            send(s, move |client, room| client.remove_member(room, &rid).map_err(|e| e.to_string()));
        }));
    } else {
        let remove_id = id.clone();
        actions = actions.child(icon_button(format!("member-remove-{id}"), icons::X, &format!("Remove {name}"), t.muted, t).size(24.0, 24.0).opacity(if busy { 0.4 } else { 1.0 }).on_press(move |s: &mut State| { if !turn_busy(s) { s.room_ui.members.confirm_remove = Some(remove_id.clone()); } }));
    }
    head = head.child(actions);
    card = card.child(head);

    // Policy: the three switches on two rows (the drawer is 300 px wide, so
    // "May be consulted" would run off the card edge on one line), then the
    // handle field at the 36 pt control height.
    let sw = |k: &str, on: bool, label: String, field: &'static str, id: String, busy: bool, s: &State| {
        row().gap(6.0).center_y()
            .child(crate::controls::switch_enabled(s, format!("member-{k}-{id}"), on, &label, !busy, move |s: &mut State| set_switch(s, &id, field, !on)))
            .child(text(label_text(field)).font(theme::label()).color(t.text_2).truncate())
    };
    fn label_text(field: &str) -> &'static str { match field { "enabled" => "Enabled", "canLead" => "Can lead", _ => "May be consulted" } }
    let policy = col().key(format!("member-policy-{id}")).w_full().gap(6.0)
        .child(row().w_full().gap(12.0).center_y()
            .child(sw("enabled", enabled, format!("Enable {name}"), "enabled", id.clone(), busy, s))
            .child(sw("canlead", can_lead, format!("Let {name} lead"), "canLead", id.clone(), busy, s)))
        .child(row().w_full().gap(12.0).center_y()
            .child(sw("consultable", consultable, format!("Allow consulting {name}"), "consultable", id.clone(), busy, s)));
    card = card.child(policy);

    let edit = s.room_ui.members.handles.get(&id).cloned().unwrap_or_else(|| TextEdit::new(value(member, "handle")));
    let hid = id.clone();
    let hid_submit = id.clone();
    let field = rune_kit::TextInput::new(&edit).plain().label(format!("{name}'s handle")).width(None).height(36.0).placeholder(value(member, "handle").to_string())
        .on_edit(move |s: &mut State| s.room_ui.members.handles.entry(hid.clone()).or_default())
        .on_submit(move |s: &mut State, _tx: &mut rune::Tx| commit_handle(s, &hid_submit))
        .build(&s.kit).key(format!("member-handle-{id}"));
    let save_id = id.clone();
    let mut handle_row = row().key(format!("member-handle-row-{id}")).w_full().gap(8.0).center_y()
        .child(text("@").font(theme::small()).color(t.muted))
        .child(row().min_h(36.0).px(10.0).radius(8.0).fill(t.hover()).border(1.0, t.hairline()).child(field).grow(1.0).min_w(0.0))
        .child(small_button(s, &format!("member-handle-save-{id}"), "Save", 52.0, busy || !handle_dirty || !handle_valid(&draft), move |s: &mut State| commit_handle(s, &save_id)));
    if s.room_ui.busy == Some("member") { handle_row = handle_row.child(text("Saving…").font(theme::label()).color(t.muted)); }
    card = card.child(handle_row);

    // The consultation allowlist, folded until opened (web `Collapse`).
    let others: Vec<&serde_json::Value> = members.iter().filter(|other| value(other, "id") != id).collect();
    if !others.is_empty() {
        let open = s.room_ui.members.consults_open.contains(&id);
        let head_label = if consultants.is_empty() { "May consult nobody".to_string() } else { format!("May consult {} {}", consultants.len(), if consultants.len() == 1 { "member" } else { "members" }) };
        let toggle_id = id.clone();
        let mut allow = col().key(format!("member-allowlist-{id}")).w_full().gap(6.0)
            .child(row().key(format!("member-allowlist-head-{id}")).w_full().h(28.0).gap(6.0).center_y().role("button").label(head_label.clone()).expanded(open).focusable(true).hover(t.hover())
                .on_press(move |s: &mut State| { if !s.room_ui.members.consults_open.remove(&toggle_id) { s.room_ui.members.consults_open.insert(toggle_id.clone()); } })
                .child(text(head_label).font(theme::label()).color(t.text_2))
                .child(icon("allowlist-chevron", icons::CHEVRON_DOWN, 12.0, t.muted).rotate(if open { 0.0 } else { -90f32.to_radians() }).rotate_motion(theme::FOLD_TURN)));
        if open {
            let mut chips = row().key(format!("member-consults-{id}")).w_full().gap(6.0).wrap();
            for other in others {
                let other_id = value(other, "id").to_string();
                let on = consultants.contains(&other_id);
                let other_consultable = other["consultable"].as_bool().unwrap_or(false);
                let disabled = busy || (!other_consultable && !on);
                let other_name = value(other, "name").to_string();
                let other_handle = value(other, "handle").to_string();
                let member_clone = member.clone();
                chips = chips.child(row().key(format!("consult-{id}-{other_id}")).h(28.0).px(9.0).gap(5.0).radius(14.0).center_y().role("button").label(format!("Let {name} consult {other_name}")).focusable(true)
                    .fill(if on { t.accent.alpha(0.14) } else { Color::TRANSPARENT }).border(1.0, if on { t.accent.alpha(0.5) } else { t.hairline() }).hover(t.hover()).opacity(if disabled { 0.45 } else { 1.0 })
                    .on_press(move |s: &mut State| { if !disabled { toggle_consultant(s, &member_clone, &other_id) } })
                    .child(icon("consult-mark", if on { icons::CHECK } else { icons::PLUS }, 12.0, if on { t.accent } else { t.muted }))
                    .child(text(other_name).font(theme::label()).color(if on { t.accent } else { t.text_2 }))
                    .child(text(format!("@{other_handle}")).font(theme::label()).color(t.muted)));
            }
            allow = allow.child(chips.transition(Transition::opacity()).transition_motion(theme::ENTER, theme::LEAVE));
        }
        card = card.child(allow);
    }
    card
}

fn add_card(s: &State, busy: bool) -> El {
    let t = &s.theme;
    let room = s.room_ui.state.as_ref();
    let members = room.map_or_else(Vec::new, |room| ordered_members(&room.room));
    let handle = s.room_ui.members.add_handle.text.clone();
    let handle_ok = handle_valid(&handle);
    let duplicate = members.iter().any(|member| value(member, "handle").eq_ignore_ascii_case(&handle));
    let mut card = col().key("member-add-card").w_full().gap(10.0).px(12.0).py(12.0).radius(10.0).fill(t.card()).border(1.0, t.hairline());
    card = card.child(text("Add a member").font(theme::heading()).color(t.text));
    if let Some(bots) = s.team.bots.as_ref() {
        let mut picks = row().key("member-add-bots").w_full().gap(6.0).wrap();
        for bot in bots {
            let selected = bot.id == s.room_ui.members.add_bot;
            let id = bot.id.clone();
            let bot_name = bot.name.clone();
            picks = picks.child(row().key(format!("member-add-bot-{id}")).h(30.0).px(9.0).radius(8.0).center_y().role("button").label(format!("Add {bot_name}")).focusable(true)
                .fill(if selected { t.accent.alpha(0.14) } else { Color::TRANSPARENT }).border(1.0, if selected { t.accent.alpha(0.5) } else { t.hairline() }).hover(t.hover())
                .on_press(move |s: &mut State| {
                    s.room_ui.members.add_bot = id.clone();
                    if let Some(bot) = s.team.bots.as_ref().and_then(|bots| bots.iter().find(|bot| bot.id == id)) {
                        s.room_ui.members.add_handle = TextEdit::new(awui_view::room_mentions::handle_from(&bot.name));
                    }
                })
                .child(text(bot_name).font(theme::label()).color(if selected { t.accent } else { t.text_2 })));
        }
        card = card.child(picks);
    }
    let desc = if !handle_ok { "1–32 letters, digits, _ or -, starting with a letter or digit.".to_string() } else if duplicate { format!("Another member already uses @{handle}.") } else { "How the room mentions it.".into() };
    let edit = &s.room_ui.members.add_handle;
    let field = rune_kit::TextInput::new(edit).plain().label("Handle for the new member").width(None).height(36.0).placeholder("handle")
        .on_edit(|s: &mut State| &mut s.room_ui.members.add_handle)
        .on_submit(|s: &mut State, _tx: &mut rune::Tx| add_member(s))
        .build(&s.kit).key("member-add-handle");
    card = card.child(text("Handle").font(theme::label()).color(t.text_2));
    card = card.child(row().key("member-add-handle-row").w_full().gap(8.0).center_y()
        .child(text("@").font(theme::small()).color(t.muted))
        .child(row().min_h(36.0).px(10.0).radius(8.0).fill(t.hover()).border(1.0, t.hairline()).child(field).grow(1.0).min_w(0.0)));
    card = card.child(text(desc).font(theme::label()).color(t.muted).wrap());
    card = card.child(row().w_full().gap(8.0).justify_end()
        .child(small_button(s, "member-add-cancel", "Cancel", 64.0, false, |s: &mut State| s.room_ui.members.adding = false))
        .child(small_button(s, "member-add-submit", "Add to room", 96.0, busy || !handle_ok || duplicate || s.room_ui.members.add_bot.is_empty(), |s: &mut State| add_member(s))));
    card
}

/// The drawer itself: header, lead picker, roster, add-a-member. The body
/// carries the header's 12 px inset on every side.
pub fn drawer(s: &State) -> El {
    let t = &s.theme;
    let busy = turn_busy(s) || s.room_ui.busy.is_some();
    let name = s.room_ui.state.as_ref().map_or_else(|| "Room".into(), |room| value(&room.room, "name").to_string());
    let members = s.room_ui.state.as_ref().map_or_else(Vec::new, |room| ordered_members(&room.room));
    let mut body = col().key("room-members-body").w_full().gap(10.0);
    if let Some(notice) = &s.room_ui.members.notice {
        body = body.child(text(notice.clone()).font(theme::small()).color(t.danger).wrap());
    }
    body = body.child(lead_card(s, &members, busy));
    let mut roster = col().key("member-roster").w_full().gap(10.0);
    for (index, member) in members.iter().enumerate() {
        roster = roster.child(member_row(s, member, &members, index, busy));
    }
    body = body.child(roster);
    if s.room_ui.members.adding {
        body = body.child(add_card(s, busy));
    } else {
        let (label, act): (String, fn(&mut State)) = match s.team.bots.as_ref() {
            None => ("Loading bots…".into(), |_| {}),
            Some(bots) if bots.is_empty() => ("Create a bot first".into(), |s: &mut State| crate::team_ui::open_bot_editor(s, None)),
            Some(_) => ("Add a member".into(), |s: &mut State| {
                s.room_ui.members.adding = true;
                if s.room_ui.members.add_bot.is_empty() {
                    if let Some(bot) = s.team.bots.as_ref().and_then(|bots| bots.first()) {
                        s.room_ui.members.add_bot = bot.id.clone();
                        s.room_ui.members.add_handle = TextEdit::new(awui_view::room_mentions::handle_from(&bot.name));
                    }
                }
            }),
        };
        let disabled = busy || s.team.bots.is_none();
        let add = row().key("member-add-open").w_full().h(32.0).px(10.0).gap(7.0).radius(8.0).center_y().role("button").label(label.clone()).focusable(true).fill(t.hover()).hover(t.active()).opacity(if disabled { 0.45 } else { 1.0 })
            .on_press(move |s: &mut State| if !disabled { act(s) })
            .child(icon("member-add-plus", icons::PLUS, 13.0, t.accent))
            .child(text(label).font(theme::label()).color(t.text_2));
        if s.team.bots.as_ref().is_some_and(|bots| bots.is_empty()) {
            body = body.child(add);
            body = body.child(text("A bot is a reusable profile: a harness, a model, and its instructions. Create one to add it here.").font(theme::label()).color(t.muted).wrap());
        } else {
            body = body.child(add);
        }
    }
    col().key("room-members-drawer").w(300.0).h_full().fill(t.surface).border(1.0, t.hairline())
        .transition(Transition::offset(16.0, 0.0).combined(Transition::opacity())).transition_motion(theme::SPRING_ANIM, theme::LEAVE)
        .child(col().key("room-members-inner").w_full().h_full().px(12.0).py(12.0).gap(10.0)
            .child(row().w_full().center_y().child(text(format!("{name}: members")).font(theme::title()).color(t.text).truncate().min_w(0.0).grow(1.0)).child(icon_button("room-members-close", icons::X, "Close members", t.muted, t).on_press(|s: &mut State| s.room_ui.members_open = false)))
            .child(col().key("room-members-scroll").w_full().grow(1.0).min_h(0.0).scroll(rune::ScrollSpec { stick_bottom: false }).child(body)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handle_rule_matches_the_web_pattern() {
        assert!(handle_valid("scout-1"));
        assert!(handle_valid("a"));
        assert!(!handle_valid(""));
        assert!(!handle_valid("_scout"));
        assert!(!handle_valid(" scout"));
        assert!(!handle_valid("scout "));
        assert!(!handle_valid("scout!"));
        assert!(!handle_valid(&"a".repeat(33)));
    }

    #[test]
    fn seeding_takes_the_room_handles() {
        let mut s = State::new();
        crate::room_ui::open(&mut s, "release");
        seed_handles(&mut s);
        assert_eq!(s.room_ui.members.handles.get("atlas").map(|edit| edit.text.as_str()), Some("atlas"));
        assert_eq!(s.room_ui.members.handles.get("scout").map(|edit| edit.text.as_str()), Some("scout"));
    }
}
