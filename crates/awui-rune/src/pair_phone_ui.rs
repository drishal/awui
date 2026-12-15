//! Pair a phone (`dialogs.tsx`'s `PairDialog`): the server bootstrap's sign-in URLs, one Copy button each, the
//! username the phone signs in as, and the plain-HTTP note. This is NOT the linked-computer sheet
//! (`pairing_ui`, "Link a computer" in Settings → Computers): a phone signs in with the server password at
//! these URLs. The URLs refresh from `GET /api/bootstrap` on every open; a failed read keeps the last ones.

use rune::{El, col, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize};

use crate::theme;
use crate::State;

/// What the dialog keeps: open, the last read's URLs and username, which URL was just copied, and the read out.
#[derive(Default)]
pub struct PairPhone {
    pub open: bool,
    pub urls: Vec<String>,
    pub username: Option<String>,
    pub copied: Option<String>,
    pub rx: Option<std::sync::mpsc::Receiver<(Vec<String>, Option<String>)>>,
}

pub fn open(s: &mut State) {
    s.pair_phone.open = true;
    s.pair_phone.copied = None;
    let Some(client) = crate::metadata_client(s) else { return };
    let (tx, rx) = std::sync::mpsc::channel();
    s.pair_phone.rx = Some(rx);
    std::thread::spawn(move || {
        let _ = tx.send(match client.bootstrap() {
            Ok(boot) => (boot.pairing.urls, boot.auth.username),
            Err(_) => (Vec::new(), None),
        });
    });
}

pub fn close(s: &mut State) {
    s.pair_phone.open = false;
}

/// Drain the bootstrap read an open kicked off; a failed read (empty URLs) never clears a good one already shown.
pub fn poll(s: &mut State) {
    let Some(rx) = &s.pair_phone.rx else { return };
    match rx.try_recv() {
        Ok((urls, username)) => {
            s.pair_phone.rx = None;
            if !urls.is_empty() || s.pair_phone.urls.is_empty() {
                s.pair_phone.urls = urls;
                s.pair_phone.username = username;
            }
        }
        Err(std::sync::mpsc::TryRecvError::Disconnected) => s.pair_phone.rx = None,
        Err(std::sync::mpsc::TryRecvError::Empty) => {}
    }
}

pub fn dialog(s: &State, window: (f32, f32)) -> Option<El> {
    if !s.pair_phone.open { return None; }
    let t = &s.theme;
    let mut body = col().key("pair-phone-body").w_full().px(20.0).pt(16.0).pb(20.0).gap(14.0);
    if s.pair_phone.urls.is_empty() {
        body = body.child(text("Other devices are off. Set a login with npm run set-password, then restart with HOST=0.0.0.0 for your LAN, or with ALLOWED_HOSTS=<machine>.<tailnet>.ts.net plus tailscale serve --bg http://127.0.0.1:4783 for Tailscale.").font(theme::small()).color(t.text_2).wrap());
    } else {
        let who = match &s.pair_phone.username {
            Some(name) if !name.is_empty() => format!(" as “{name}”"),
            _ => String::new(),
        };
        body = body.child(text(format!("Open one of these on your phone and sign in{who}. The session lasts 30 days; changing the password with npm run set-password signs every device out.")).font(theme::small()).color(t.text_2).wrap());
        for url in &s.pair_phone.urls {
            let copied = s.pair_phone.copied.as_deref() == Some(url.as_str());
            let copy_url = url.clone();
            let copy = Button::new(if copied { "Copied" } else { "Copy" })
                .variant(ButtonVariant::Outline)
                .control_size(ControlSize::Small)
                .build(&s.kit)
                .key(format!("pair-phone-copy-{url}"))
                .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                    s.pair_phone.copied = Some(copy_url.clone());
                    tx.copy(copy_url.clone());
                });
            // The web's `.pair-url`: the address in a hover-fill mono chip (12 px, 6x8 padding, 8 radius),
            // Copy at the right on the same row.
            body = body.child(row().key(format!("pair-phone-url-{url}")).w_full().gap(8.0).center_y()
                .child(row().grow(1.0).min_w(0.0).px(8.0).py(6.0).radius(8.0).fill(t.hover()).child(text(url.clone()).font(theme::mono_small()).color(t.text).truncate()))
                .child(copy));
        }
        body = body.child(text("LAN addresses are plain HTTP: prefer Tailscale when you are away from home.").font(theme::label()).color(t.muted).wrap());
    }
    Some(crate::dialog::shell(s, "pair-phone", "Pair a phone", 480.0, window, close, body))
}
