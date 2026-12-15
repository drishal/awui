//! Share as guest link (`App.tsx`'s share dialog, `guests.ts`): one expiring
//! link for this chat, shown once with Copy; the live links with revoke; and
//! the messages a guest queued, released (`Send`) or dropped (`Dismiss`) here.
//! The guest view itself (`/guest/:token`) is a web page the server serves —
//! it is intentionally not drawn here (an intentional difference, recorded in
//! the lane report). Expiry is the server's fixed 24 hours, as the web offers
//! it; there is no client-side choice to send.

use std::sync::mpsc::Receiver;

use rune::{El, col, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize};
use serde_json::Value;

use awui_view::computers::expiry_words;

use crate::dialog;
use crate::theme;
use crate::State;

/// One queued guest message, as the owner reads it in `GuestView.pending`.
#[derive(Clone)]
pub struct GuestMessage {
    pub id: String,
    pub text: String,
    pub at: f64,
}

/// One live guest link of this chat (the server's `GuestView`).
#[derive(Clone)]
pub struct GuestLink {
    pub id: String,
    pub expires_at: f64,
    pub claimed: bool,
    pub pending: Vec<GuestMessage>,
}

/// What the dialog keeps. `links` is `None` while the first read is out.
#[derive(Default)]
pub struct GuestShare {
    pub open: bool,
    pub links: Option<Vec<GuestLink>>,
    /// The just-created link's absolute URL, shown once for copying.
    pub created_url: Option<String>,
    pub copied: bool,
    pub error: Option<String>,
    /// What is in flight: "load", "create", "revoke", "send" or "dismiss".
    pub busy: Option<&'static str>,
    rx: Option<Receiver<Reply>>,
}

enum Reply {
    List(Result<Vec<GuestLink>, String>),
    Created(Result<(String, Vec<GuestLink>), String>),
    Changed(Result<Vec<GuestLink>, String>),
}

fn client(s: &State) -> Option<awui_client::Client> {
    s.session.as_ref().map(|session| session.http_client())
}

/// This chat as the guest routes name it: harness, native id (the part after
/// the first `:` of `sessionId`, as the web slices it) and workspace id.
fn target(s: &State) -> Option<(String, String, String)> {
    let value = &s.session.as_ref()?.value;
    let harness = value.get("harnessId")?.as_str()?.to_string();
    let session_id = value.get("sessionId")?.as_str()?;
    let native = match session_id.find(':') {
        Some(at) => &session_id[at + 1..],
        None => session_id,
    };
    if native.is_empty() {
        return None;
    }
    let workspace = value.get("workspace")?.get("id")?.as_str()?.to_string();
    Some((harness, native.to_string(), workspace))
}

fn parse_links(value: &Value) -> Vec<GuestLink> {
    let Some(rows) = value.get("guests").and_then(Value::as_array) else { return Vec::new() };
    rows.iter()
        .filter_map(|row| {
            let pending = row
                .get("pending")
                .and_then(Value::as_array)
                .map(|msgs| {
                    msgs.iter()
                        .filter_map(|m| {
                            Some(GuestMessage {
                                id: m.get("id")?.as_str()?.to_string(),
                                text: m.get("text")?.as_str()?.to_string(),
                                at: m.get("at").and_then(Value::as_f64).unwrap_or(0.0),
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();
            Some(GuestLink {
                id: row.get("id")?.as_str()?.to_string(),
                expires_at: row.get("expiresAt").and_then(Value::as_f64).unwrap_or(0.0),
                claimed: row.get("browserSession").and_then(Value::as_str) == Some("bound"),
                pending,
            })
        })
        .collect()
}

fn load(client: awui_client::Client, harness: String, native: String) -> Result<Vec<GuestLink>, String> {
    client.guest_links(&harness, &native).map(|value| parse_links(&value)).map_err(|e| e.to_string())
}

/// Open the dialog and read this chat's live links (the menu's "Share as guest link").
pub fn open(s: &mut State) {
    s.guest_share.open = true;
    s.guest_share.created_url = None;
    s.guest_share.copied = false;
    s.guest_share.error = None;
    if s.guest_share.links.is_some() || s.guest_share.rx.is_some() {
        return;
    }
    let (Some(client), Some((harness, native, _))) = (client(s), target(s)) else {
        s.guest_share.links = Some(Vec::new());
        s.guest_share.error = Some("Guest links need a running server.".into());
        return;
    };
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(Reply::List(load(client, harness, native)));
    });
    s.guest_share.rx = Some(rx);
    s.guest_share.busy = Some("load");
}

/// Create one link; its URL is kept for copying and the list is read back.
pub fn create(s: &mut State) {
    if s.guest_share.busy.is_some() {
        return;
    }
    let (Some(client), Some((harness, native, workspace))) = (client(s), target(s)) else {
        s.guest_share.error = Some("Guest links need a running server.".into());
        return;
    };
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let reply = (|| {
            let created = client.create_guest_link(&harness, &native, &workspace).map_err(|e| e.to_string())?;
            let url = created.get("url").and_then(Value::as_str).unwrap_or_default().to_string();
            let absolute = format!("{}{}", client.base().trim_end_matches('/'), url);
            Ok((absolute, load(client.clone(), harness, native)?))
        })();
        let _ = tx.send(Reply::Created(reply));
    });
    s.guest_share.rx = Some(rx);
    s.guest_share.busy = Some("create");
    s.guest_share.error = None;
}

fn mutate(s: &mut State, what: &'static str, run: impl FnOnce(awui_client::Client, String, String) -> Result<(), String> + Send + 'static) {
    if s.guest_share.busy.is_some() {
        return;
    }
    let (Some(client), Some((harness, native, _))) = (client(s), target(s)) else {
        s.guest_share.error = Some("Guest links need a running server.".into());
        return;
    };
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let reply = (|| {
            run(client.clone(), harness.clone(), native.clone())?;
            load(client, harness, native)
        })();
        let _ = tx.send(Reply::Changed(reply));
    });
    s.guest_share.rx = Some(rx);
    s.guest_share.busy = Some(what);
    s.guest_share.error = None;
}

/// Revoke one link, then read the list back.
pub fn revoke(s: &mut State, id: &str) {
    let id = id.to_string();
    mutate(s, "revoke", move |client, _, _| client.revoke_guest_link(&id).map_err(|e| e.to_string()));
}

/// Release one queued guest message into this chat, then read the list back.
pub fn send_message(s: &mut State, guest_id: &str, message_id: &str) {
    let (guest_id, message_id) = (guest_id.to_string(), message_id.to_string());
    mutate(s, "send", move |client, _, _| client.send_guest_message(&guest_id, &message_id).map_err(|e| e.to_string()));
}

/// Drop one queued guest message unanswered, then read the list back.
pub fn dismiss_message(s: &mut State, guest_id: &str, message_id: &str) {
    let (guest_id, message_id) = (guest_id.to_string(), message_id.to_string());
    mutate(s, "dismiss", move |client, _, _| client.dismiss_guest_message(&guest_id, &message_id).map_err(|e| e.to_string()));
}

pub fn close(s: &mut State) {
    s.guest_share.open = false;
}

/// Land a worker reply. Returns true when anything settled this frame.
pub fn poll(s: &mut State, tx: &mut rune::Tx) -> bool {
    let Some(rx) = &s.guest_share.rx else { return false };
    let Ok(reply) = rx.try_recv() else {
        tx.wake_after(std::time::Duration::from_millis(16));
        return false;
    };
    s.guest_share.rx = None;
    s.guest_share.busy = None;
    match reply {
        Reply::List(Ok(links)) => {
            s.guest_share.links = Some(links);
            s.guest_share.error = None;
        }
        Reply::List(Err(error)) => {
            s.guest_share.links = Some(Vec::new());
            s.guest_share.error = Some(error);
        }
        Reply::Created(Ok((url, links))) => {
            s.guest_share.created_url = Some(url);
            s.guest_share.copied = false;
            s.guest_share.links = Some(links);
            s.guest_share.error = None;
        }
        Reply::Created(Err(error)) | Reply::Changed(Err(error)) => s.guest_share.error = Some(error),
        Reply::Changed(Ok(links)) => {
            s.guest_share.links = Some(links);
            s.guest_share.error = None;
        }
    }
    true
}

fn small_button(s: &State, key: String, label: &str, variant: ButtonVariant, disabled: bool, act: impl Fn(&mut State) + 'static) -> El {
    Button::new(label.to_string())
        .variant(variant)
        .control_size(ControlSize::Small)
        .disabled(disabled)
        .on_press(act)
        .build(&s.kit)
        .key(key)
}

/// The share dialog, or `None` while closed. The body carries the header's
/// 20 px side inset and a 12 px top inset under the divider (the fixed
/// pattern of `pair_phone_ui`), so nothing sits flush to the header rule.
pub fn dialog(s: &State, window: (f32, f32)) -> Option<El> {
    if !s.guest_share.open {
        return None;
    }
    let t = &s.theme;
    let busy = s.guest_share.busy.is_some();
    let mut body = col().key("guest-body").w_full().px(20.0).pt(12.0).pb(20.0).gap(14.0);
    body = body.child(
        text("Anyone with this link sees this chat's text (replies included) for 24 hours, and can queue a message you send yourself. Messages never run before you release them.")
            .font(theme::small())
            .color(t.text_2)
            .wrap(),
    );
    body = body.child(
        text("The link is bound to the first browser that opens it; a second is refused.")
            .font(theme::label())
            .color(t.muted)
            .wrap(),
    );
    if let Some(url) = &s.guest_share.created_url {
        let copied = s.guest_share.copied;
        let copy_url = url.clone();
        body = body.child(
            row().key("guest-created").w_full().gap(8.0).center_y()
                .child(row().grow(1.0).min_w(0.0).px(8.0).py(6.0).radius(8.0).fill(t.hover()).child(text(url.clone()).font(theme::mono_small()).color(t.text).truncate()))
                .child(
                    Button::new(if copied { "Copied" } else { "Copy link" })
                        .variant(ButtonVariant::Outline)
                        .control_size(ControlSize::Small)
                        .build(&s.kit)
                        .key("guest-copy")
                        .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                            s.guest_share.copied = true;
                            tx.copy(copy_url.clone());
                        }),
                ),
        );
    }
    if let Some(error) = &s.guest_share.error {
        body = body.child(text(error.clone()).font(theme::small()).color(t.danger).wrap());
    }
    // The live links and what their guests queued. A link's pending messages
    // sit under it, each with its own Send/Dismiss (the owner review step).
    match &s.guest_share.links {
        None => body = body.child(text("Loading…").font(theme::small()).color(t.muted)),
        Some(links) if links.is_empty() => body = body.child(text("None yet").font(theme::small()).color(t.muted)),
        Some(links) => {
            body = body.child(text("Guest links").font(theme::label()).color(t.muted));
            for link in links {
                let state = if link.claimed { "Claimed" } else { "Unused" };
                let expires = expiry_words(link.expires_at as i64, crate::wall_ms());
                let revoke_id = link.id.clone();
                let mut block = col().key(format!("guest-link-{}", link.id)).w_full().gap(8.0).px(12.0).py(10.0).radius(10.0).fill(t.card()).border(1.0, t.hairline())
                    .child(
                        row().w_full().gap(8.0).center_y()
                            .child(text(format!("{state}; {expires}")).font(theme::small()).color(t.text).truncate().grow(1.0).min_w(0.0))
                            .child(small_button(s, format!("guest-revoke-{}", link.id), "Revoke", ButtonVariant::Ghost, busy, move |s: &mut State| revoke(s, &revoke_id))),
                    );
                for message in &link.pending {
                    let (guest_id, message_id) = (link.id.clone(), message.id.clone());
                    let (send_guest, send_msg) = (guest_id.clone(), message_id.clone());
                    let (dismiss_guest, dismiss_msg) = (guest_id.clone(), message_id.clone());
                    block = block.child(
                        col().key(format!("guest-message-{}", message.id)).w_full().gap(8.0).px(12.0).py(10.0).radius(10.0).fill(t.surface).border(1.0, t.hairline())
                            .child(text(message.text.clone()).font(theme::small()).color(t.text).wrap())
                            .child(
                                row().w_full().gap(8.0).center_y()
                                    .child(rune::el().key(format!("guest-message-grow-{}", message.id)).grow(1.0).min_w(0.0))
                                    .child(small_button(s, format!("guest-send-{}-{}", guest_id, message_id), "Send", ButtonVariant::Outline, busy, move |s: &mut State| send_message(s, &send_guest, &send_msg)))
                                    .child(small_button(s, format!("guest-dismiss-{}-{}", guest_id, message_id), "Dismiss", ButtonVariant::Ghost, busy, move |s: &mut State| dismiss_message(s, &dismiss_guest, &dismiss_msg))),
                            ),
                    );
                }
                body = body.child(block);
            }
        }
    }
    let creating = s.guest_share.busy == Some("create");
    body = body.child(
        row().key("guest-actions").w_full().gap(8.0).center_y()
            .child(small_button(s, "guest-create".to_string(), if creating { "Creating…" } else { "Create guest link" }, ButtonVariant::Contrast, busy, create))
            .child(rune::el().key("guest-actions-grow").grow(1.0).min_w(0.0))
            .child(small_button(s, "guest-done".to_string(), "Done", ButtonVariant::Ghost, false, close)),
    );
    Some(dialog::shell(s, "guest-link", "Guest link", 520.0, window, close, body))
}
