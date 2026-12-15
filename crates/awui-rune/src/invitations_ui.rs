//! Settings → Invitations (`InvitationsPanel.tsx`, `settings.css`'s `.invite-*`): limited sign-in
//! links, each with the grants it may use. The server mints one and answers its `/login?invite=…`
//! path once — the only time the secret exists on this side — so the link is shown once, copied from
//! that one answer, and never logged or requested again. Revoking is immediate on the next request.
//!
//! The panel reads its list and the grant vocabulary from the server; with no server it draws the
//! fixed vocabulary and says there is nothing to read or create here, rather than inventing invites.

use std::sync::mpsc::Receiver;

use rune::{El, TextEdit, TextStyle, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, TextInput};

use crate::State;
use crate::theme::{self, Theme};
use crate::ui::{icon, icon_button, icons};

/// The grants' words, as the web panel reads them (`InvitationsPanel.tsx`'s `GRANT_LABEL`).
pub const GRANT_LABEL: &[(&str, &str)] = &[
    ("chat.read", "Read chats"),
    ("chat.write", "Send and manage chats"),
    ("chat.approve", "Approve"),
    ("settings.manage", "Manage settings"),
    ("workspaces.manage", "Open workspaces"),
    ("routines.manage", "Manage routines"),
    ("boards.manage", "Manage board rooms"),
];

/// What a worker sends back. Creation keeps the one-time link even when the refresh after it fails.
pub enum Msg {
    Loaded(Result<awui_api::invite::InvitesReply, String>),
    Created(Result<(String, Result<awui_api::invite::InvitesReply, String>), String>),
    Revoked(Result<awui_api::invite::InvitesReply, String>),
}

pub struct InvitationsState {
    /// A server read landed (or this window has no server and there is nothing to read).
    pub loaded: bool,
    pub list: Option<awui_api::invite::InvitesReply>,
    /// The last refusal, in the server's words.
    pub error: Option<String>,
    pub name: TextEdit,
    /// The grants ticked for the next invitation; the web starts with `chat.read`.
    pub picked: Vec<String>,
    /// The link of the invitation just made: shown once, because the server never reads its secret again.
    pub issued: Option<String>,
    pub busy: bool,
    /// This window has no server: the fixed vocabulary draws, and Create says why it cannot.
    pub offline: bool,
    pub rx: Option<Receiver<Msg>>,
}

impl Default for InvitationsState {
    fn default() -> Self {
        InvitationsState {
            loaded: false,
            list: None,
            error: None,
            name: TextEdit::new(""),
            picked: vec!["chat.read".to_string()],
            issued: None,
            busy: false,
            offline: false,
            rx: None,
        }
    }
}

/// One row the section draws: its stable key, the words a search reads, and its control (`stack_row`).
pub struct Row {
    pub key: &'static str,
    pub label: &'static str,
    pub hint: &'static str,
    pub control: El,
    pub last: bool,
}

fn client(s: &State) -> Option<awui_client::Client> {
    s.session.as_ref().and_then(|session| session.file_client()).map(|(client, _)| client)
}

/// Read the list once for this Settings opening. Reopening reads again (another device may have minted one).
pub fn load(s: &mut State) {
    if s.invitations.rx.is_some() {
        return;
    }
    let Some(client) = client(s) else {
        s.invitations.offline = true;
        s.invitations.loaded = true;
        s.invitations.busy = false;
        return;
    };
    s.invitations.offline = false;
    s.invitations.error = None;
    s.invitations.busy = true;
    let (tx, rx) = std::sync::mpsc::channel();
    s.invitations.rx = Some(rx);
    std::thread::spawn(move || {
        let _ = tx.send(Msg::Loaded(client.invites().map_err(refusal)));
    });
}

/// The server's own words for a refusal (the web's `errorText`): an HTTP error carries its message,
/// anything else its transport or decode text.
fn refusal(error: awui_client::ApiError) -> String {
    match error {
        awui_client::ApiError::Http { message, .. } if !message.trim().is_empty() => message,
        other => other.to_string(),
    }
}

/// Whether Create may ask: a name, one grant, a server, and no call already out.
fn can_create(s: &State) -> bool {
    !s.invitations.offline && !s.invitations.busy && !s.invitations.name.text.trim().is_empty() && !s.invitations.picked.is_empty()
}

/// `POST /api/invites`, then the list again. The link is kept from the first answer even if the second fails.
pub fn create(s: &mut State) {
    if !can_create(s) {
        return;
    }
    let Some(client) = client(s) else {
        s.invitations.offline = true;
        return;
    };
    let Some(base) = s.session.as_ref().map(|session| session.base.clone()) else { return };
    let name = s.invitations.name.text.trim().to_string();
    let grants = s.invitations.picked.clone();
    s.invitations.busy = true;
    s.invitations.error = None;
    let (tx, rx) = std::sync::mpsc::channel();
    s.invitations.rx = Some(rx);
    std::thread::spawn(move || {
        let result = client
            .create_invite(&name, &grants)
            .map(|made| {
                // The server answers a path; the link a device needs is absolute for this server.
                let url = format!("{}{}", base.trim_end_matches('/'), made.url);
                let list = client.invites().map_err(refusal);
                (url, list)
            })
            .map_err(refusal);
        let _ = tx.send(Msg::Created(result));
    });
}

/// `DELETE /api/invites/{id}`, then the list again: the revoked row leaves at once.
pub fn revoke(s: &mut State, id: String) {
    if s.invitations.busy {
        return;
    }
    let Some(client) = client(s) else {
        s.invitations.offline = true;
        return;
    };
    s.invitations.busy = true;
    s.invitations.error = None;
    let (tx, rx) = std::sync::mpsc::channel();
    s.invitations.rx = Some(rx);
    std::thread::spawn(move || {
        let result = match client.revoke_invite(&id) {
            Ok(()) => client.invites().map_err(refusal),
            Err(e) => Err(refusal(e)),
        };
        let _ = tx.send(Msg::Revoked(result));
    });
}

/// The bottom notice the web draws under the card, when the last call failed.
pub fn error(s: &State) -> Option<String> {
    let error = s.invitations.error.as_ref()?;
    let bounded: String = error.chars().take(512).collect();
    Some(if bounded.is_empty() { "Invitations could not be read.".to_string() } else { bounded })
}

fn apply(s: &mut State, list: Result<awui_api::invite::InvitesReply, String>) {
    match list {
        Ok(list) => {
            s.invitations.list = Some(list);
            s.invitations.error = None;
        }
        Err(error) => s.invitations.error = Some(error),
    }
    s.invitations.loaded = true;
}

/// Apply a worker's answer. Returns whether anything changed; asks to be woken while a call is out.
pub fn poll(s: &mut State, tx: &mut rune::Tx) -> bool {
    let Some(rx) = s.invitations.rx.take() else { return false };
    match rx.try_recv() {
        Ok(Msg::Loaded(result)) => {
            s.invitations.busy = false;
            apply(s, result);
            true
        }
        Ok(Msg::Created(Ok((url, list)))) => {
            s.invitations.busy = false;
            s.invitations.name = TextEdit::new("");
            s.invitations.issued = Some(url);
            apply(s, list);
            true
        }
        Ok(Msg::Created(Err(error))) => {
            s.invitations.busy = false;
            s.invitations.error = Some(error);
            true
        }
        Ok(Msg::Revoked(result)) => {
            s.invitations.busy = false;
            apply(s, result);
            true
        }
        Err(std::sync::mpsc::TryRecvError::Empty) => {
            s.invitations.rx = Some(rx);
            tx.wake_after(std::time::Duration::from_millis(16));
            false
        }
        Err(std::sync::mpsc::TryRecvError::Disconnected) => {
            s.invitations.busy = false;
            false
        }
    }
}

/// A grant's name as the panel reads it; an unknown grant still shows (never silently dropped).
fn grant_label(grant: &str) -> &str {
    GRANT_LABEL.iter().find(|(id, _)| *id == grant).map(|(_, label)| *label).unwrap_or(grant)
}

/// One grant's tick: a 14 px box and its name, the web's native checkbox with `accent-color`.
fn grant_box(s: &State, grant: &str) -> El {
    let t = &s.theme;
    let on = s.invitations.picked.iter().any(|p| p == grant);
    let id = grant.to_string();
    let mark = if on {
        el().size(14.0, 14.0).radius(4.0).fill(t.accent).border(1.0, t.accent).center().child(icon("tick", icons::CHECK, 10.0, t.accent_fg))
    } else {
        el().size(14.0, 14.0).radius(4.0).border(1.0, t.hairline_strong())
    };
    row()
        .key(format!("invite-grant-{grant}"))
        .role("checkbox")
        .label(grant_label(grant).to_string())
        .checked(on)
        .focusable(!s.invitations.busy)
        .h(22.0)
        .gap(6.0)
        .center_y()
        .radius(4.0)
        .hover(t.hover())
        .on_press(move |s: &mut State| {
            if s.invitations.busy {
                return;
            }
            if let Some(at) = s.invitations.picked.iter().position(|p| *p == id) {
                s.invitations.picked.remove(at);
            } else {
                s.invitations.picked.push(id.clone());
            }
            // The web forgets the last link as soon as the grants are edited.
            s.invitations.issued = None;
        })
        .child(mark)
        .child(text(grant_label(grant).to_string()).font(theme::small()).color(t.text_2))
}

/// The one-time link: the notice, the path in a quiet box, and Copy.
fn issued(s: &State, t: &Theme) -> El {
    let url = s.invitations.issued.clone().unwrap_or_default();
    col()
        .key("invite-issued")
        .w_full()
        .gap(8.0)
        .child(
            text("Created. This link is shown once: copy it now and give it to that device. It signs in without your password, and only for what the invitation allows.")
                .font(theme::small())
                .color(t.text_2)
                .wrap(),
        )
        .child(
            row().w_full().gap(8.0).center_y().child(
                text(url.clone())
                    .font(theme::mono_small())
                    .color(t.muted)
                    .wrap()
                    .grow(1.0)
                    .min_w(0.0)
                    .px(8.0)
                    .py(6.0)
                    .radius(6.0)
                    .fill(t.hover()),
            )
            .child(crate::chat_ui::copy_text_button(s, "invite-copy".into(), "Copy link", "Copied", url)),
        )
}

/// The new-invitation row's control: the name, the grants, Create, and the one-time link.
fn compose(s: &State) -> El {
    let t = &s.theme;
    let grants: Vec<String> = s
        .invitations
        .list
        .as_ref()
        .map(|list| list.all.clone())
        .unwrap_or_else(|| GRANT_LABEL.iter().map(|(id, _)| (*id).to_string()).collect());
    let field = TextInput::new(&s.invitations.name)
        .label("Invitation name")
        .placeholder("e.g. Phone (read-only)")
        .width(None)
        .read_only(s.invitations.busy || s.invitations.offline)
        .on_edit(|s: &mut State| &mut s.invitations.name)
        .build(&s.kit)
        .key("invite-name");
    let mut ticks = row().w_full().gap(10.0).flex_wrap();
    for grant in &grants {
        ticks = ticks.child(grant_box(s, grant));
    }
    let ready = can_create(s);
    let create = Button::new("Create")
        .variant(ButtonVariant::Contrast)
        .control_size(ControlSize::Small)
        .leading_with(move |color| icon("create-plus", icons::PLUS, 12.0, color))
        .disabled(!ready)
        .on_press(|s: &mut State| create(s))
        .build(&s.kit)
        .key("invite-create");
    let mut body = col().key("invite-compose").w_full().gap(8.0).child(field).child(ticks).child(row().child(create));
    if s.invitations.offline {
        body = body.child(text("This window has no server, so invitations cannot be read or created here.").font(theme::small()).color(t.muted).wrap());
    }
    if s.invitations.issued.is_some() {
        body = body.child(issued(s, t));
    }
    body
}

/// The issued list: one quiet row per invitation, newest first, each revocable.
fn list(s: &State) -> El {
    let t = &s.theme;
    let mut body = col().key("invite-list").w_full();
    let invites = s.invitations.list.as_ref().map(|list| list.invites.clone()).unwrap_or_default();
    if invites.is_empty() {
        let words = if s.invitations.loaded || s.invitations.offline {
            "None issued. Existing password sign-ins keep full access."
        } else {
            "Reading…"
        };
        return body.child(text(words).font(theme::small()).color(t.muted).wrap());
    }
    for (i, invite) in invites.iter().enumerate() {
        let id = invite.id.clone();
        let names = invite.grants.iter().map(|g| grant_label(g)).collect::<Vec<_>>().join(" · ");
        let revoke = icon_button(format!("invite-revoke-{}", invite.id), icons::X, &format!("Revoke {}", invite.name), t.muted, t)
            .on_press(move |s: &mut State| revoke(s, id.clone()));
        if i > 0 {
            body = body.child(el().w_full().h(1.0).fill(t.hairline()));
        }
        body = body.child(
            row()
                .key(format!("invite-{}", invite.id))
                .w_full()
                .min_h(34.0)
                .gap(10.0)
                .center_y()
                .child(text(invite.name.clone()).font(TextStyle::new(13.0, 500.0).lh(18.0)).color(t.text))
                .child(text(names).font(theme::small()).color(t.muted).wrap().grow(1.0).min_w(0.0))
                .child(revoke),
        );
    }
    body
}

/// The panel's rows, in the web's order: the new-invitation row over the issued list.
pub fn rows(s: &State) -> Vec<Row> {
    vec![
        Row { key: "new", label: "New invitation", hint: "One name and the grants it allows.", control: compose(s), last: false },
        Row { key: "list", label: "Issued invitations", hint: "The newest first; revoke removes it and its holder's grants at once.", control: list(s), last: true },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> State {
        let mut s = State::new();
        s.invitations.list = Some(awui_api::invite::InvitesReply {
            invites: vec![
                awui_api::invite::Invite { id: "b".into(), name: "Phone".into(), grants: vec!["chat.read".into()], created_at: 2 },
                awui_api::invite::Invite { id: "a".into(), name: "Laptop".into(), grants: vec!["chat.write".into(), "chat.read".into()], created_at: 1 },
            ],
            all: GRANT_LABEL.iter().map(|(id, _)| (*id).to_string()).collect(),
        });
        s.invitations.loaded = true;
        s
    }

    #[test]
    fn create_needs_a_name_and_one_grant() {
        let mut s = state();
        assert!(!can_create(&s), "the field starts empty");
        s.invitations.name = TextEdit::new("  Phone  ");
        assert!(can_create(&s));
        s.invitations.picked.clear();
        assert!(!can_create(&s));
        s.invitations.offline = true;
        s.invitations.name = TextEdit::new("Phone");
        s.invitations.picked.push("chat.read".into());
        assert!(!can_create(&s), "a window with no server never promises a create");
    }

    #[test]
    fn the_grant_vocabulary_keeps_the_servers_order_and_words() {
        assert_eq!(grant_label("chat.read"), "Read chats");
        assert_eq!(grant_label("boards.manage"), "Manage board rooms");
        assert_eq!(grant_label("future.grant"), "future.grant", "an unknown grant is never silently dropped");
    }
}
