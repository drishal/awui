//! A pinned Team page's owner actions (`PinnedPageDialog.tsx`, `TeamPageList.tsx`,
//! `page-actions.ts`): the page dialog with its version bar, Unpin, Share as guest
//! link (shown once, for copying), and the live guest links with Revoke — plus the
//! Team list's pinned-page rows. Calls go through `awui-client` to the server's
//! `/api/team-pages` and `/api/pages` routes only. The framed document itself is a
//! live sandboxed page the web draws; the native frame stands at the version's
//! measured height with its title, as `render_ui`'s empty frame does, and the
//! page-guest view stays a web page (intentional, as `guest_ui` records). Expiry
//! is the server's fixed 24 hours; there is no client-side choice to send.

use std::sync::mpsc::Receiver;

use rune::{El, TextStyle, Transition, col, el, row, text};
use rune_kit::{Button, ButtonMetrics, ButtonVariant, BySize, ControlSize};
use serde_json::Value;

use awui_view::computers::expiry_words;

use crate::dialog;
use crate::theme;
use crate::State;

/// One immutable version of a pinned page (`PageVersionRef`).
#[derive(Clone)]
pub struct PageVersion {
    pub id: String,
    pub title: String,
    pub height: f64,
    pub heights: Option<Vec<[f64; 2]>>,
    pub at: f64,
    pub source: String,
}

/// One live page guest link (`PinnedPageView.guests`): tokens never return.
#[derive(Clone)]
pub struct PageGuest {
    pub id: String,
    pub expires_at: f64,
    pub claimed: bool,
}

/// A pinned page as its owner reads it (`PinnedPageView`).
#[derive(Clone)]
pub struct PinnedPageView {
    pub owner_kind: String,
    pub owner_id: String,
    /// The first render id: the pin's stable identity, not the shown version.
    pub render_id: String,
    pub title: String,
    pub versions: Vec<PageVersion>,
    pub guests: Vec<PageGuest>,
}

/// One owner's read for the Team list: its pages, or the refusal in its own words.
pub struct PinnedOwnerPages {
    pub kind: String,
    pub id: String,
    pub result: Result<Vec<PinnedPageView>, String>,
}

/// What the dialog keeps while a page is open.
#[derive(Default)]
pub struct PinnedPageState {
    pub page: Option<PinnedPageView>,
    /// The shown version, 0-based; opening a page shows its newest (`PinnedPageDialog`).
    pub version: usize,
    /// The just-created link's absolute URL, shown once for copying.
    pub link_url: Option<String>,
    pub copied: bool,
    pub error: Option<String>,
    /// What is in flight: "share", "revoke" or "unpin".
    pub busy: Option<&'static str>,
    rx: Option<Receiver<Reply>>,
}

enum Reply {
    /// A share landed: the one-time URL, and the page read back when that read worked.
    Shared(Result<(String, Option<PinnedPageView>), String>),
    Changed(Result<PinnedPageView, String>),
    Unpinned(Result<(), String>),
}

fn client(s: &State) -> Option<awui_client::Client> {
    s.session.as_ref().map(|session| session.http_client())
}

fn parse_version(value: &Value) -> Option<PageVersion> {
    let heights = value.get("heights").and_then(Value::as_array).map(|pairs| {
        pairs.iter().filter_map(|pair| {
            let pair = pair.as_array()?;
            Some([pair.first()?.as_f64()?, pair.get(1)?.as_f64()?])
        }).collect::<Vec<_>>()
    }).filter(|pairs| !pairs.is_empty());
    Some(PageVersion {
        id: value.get("id")?.as_str()?.to_string(),
        title: value.get("title").and_then(Value::as_str).unwrap_or_default().to_string(),
        height: value.get("height").and_then(Value::as_f64).unwrap_or(0.0),
        heights,
        at: value.get("at").and_then(Value::as_f64).unwrap_or(0.0),
        source: value.get("source").and_then(Value::as_str).unwrap_or_default().to_string(),
    })
}

/// One `PinnedPageView`, or `None` for a row with no usable version.
pub fn parse_page(value: &Value) -> Option<PinnedPageView> {
    let owner = value.get("owner")?;
    let versions: Vec<PageVersion> = value.get("versions")?.as_array()?.iter().filter_map(parse_version).collect();
    if versions.is_empty() {
        return None;
    }
    let guests = value.get("guests").and_then(Value::as_array).map(|rows| {
        rows.iter().filter_map(|row| {
            Some(PageGuest {
                id: row.get("id")?.as_str()?.to_string(),
                expires_at: row.get("expiresAt").and_then(Value::as_f64).unwrap_or(0.0),
                claimed: row.get("claimed").and_then(Value::as_bool) == Some(true)
                    || row.get("browserSession").and_then(Value::as_str) == Some("bound"),
            })
        }).collect()
    }).unwrap_or_default();
    Some(PinnedPageView {
        owner_kind: owner.get("kind")?.as_str()?.to_string(),
        owner_id: owner.get("id")?.as_str()?.to_string(),
        render_id: value.get("renderId")?.as_str()?.to_string(),
        title: value.get("title").and_then(Value::as_str).unwrap_or_default().to_string(),
        versions,
        guests,
    })
}

/// A `{pages: [...]}` answer as pages; malformed rows are skipped, never invented.
pub fn parse_pages(value: &Value) -> Vec<PinnedPageView> {
    value.get("pages").and_then(Value::as_array).map(|rows| rows.iter().filter_map(parse_page).collect()).unwrap_or_default()
}

/// The version bar's words (`Version 2 of 3 (Chat)`).
pub fn version_words(page: &PinnedPageView, version: usize) -> String {
    let current = &page.versions[version.min(page.versions.len() - 1)];
    format!("Version {} of {} ({})", version + 1, page.versions.len(), source_words(&current.source))
}

/// A version's source as the web words it; anything unlisted reads as the room.
pub fn source_words(source: &str) -> &'static str {
    match source {
        "chat" => "Chat",
        "routine" => "Routine",
        _ => "Room",
    }
}

/// The owner line's kind word (`Bot page`, `Room page`).
pub fn owner_words(kind: &str) -> &'static str {
    if kind == "bot" { "Bot" } else { "Room" }
}

/// A Team row's subline (`2 versions shared`, `1 version`).
pub fn page_subline(page: &PinnedPageView) -> String {
    let words = format!("{} version{}", page.versions.len(), if page.versions.len() == 1 { "" } else { "s" });
    if page.guests.is_empty() { words } else { format!("{words} shared") }
}

/// Read one owner's pinned pages for the Team list; a refusal stays its own row's error.
pub fn read_owner(client: &awui_client::Client, kind: &str, id: &str) -> PinnedOwnerPages {
    let result = client.team_pages(kind, id).map(|value| parse_pages(&value)).map_err(|e| e.to_string());
    PinnedOwnerPages { kind: kind.to_string(), id: id.to_string(), result }
}

/// The sample roster's pages for the stills: Atlas with one shared page, the
/// release room with one unshared two-version page.
pub fn sample_pages() -> Vec<PinnedOwnerPages> {
    let atlas: Value = serde_json::json!({
        "owner": {"kind": "bot", "id": "atlas"}, "renderId": "0123456789abcdef0123456789abcdef", "title": "Quarterly chart",
        "versions": [{"id": "0123456789abcdef0123456789abcdef", "title": "Quarterly chart", "height": 520.0, "at": 2.0, "source": "chat"}],
        "createdAt": 1.0, "updatedAt": 2.0,
        "guests": [{"id": "pg1", "expiresAt": crate::wall_ms() + 82_800_000.0, "claimed": true}]
    });
    let release: Value = serde_json::json!({
        "owner": {"kind": "room", "id": "release"}, "renderId": "fedcba9876543210fedcba9876543210", "title": "Launch notes",
        "versions": [
            {"id": "fedcba9876543210fedcba9876543210", "title": "Launch notes", "height": 480.0, "at": 1.0, "source": "room"},
            {"id": "89abcdef0123456789abcdef01234567", "title": "Launch notes", "height": 500.0, "at": 3.0, "source": "routine"}
        ],
        "createdAt": 1.0, "updatedAt": 3.0, "guests": []
    });
    vec![
        PinnedOwnerPages { kind: "bot".into(), id: "atlas".into(), result: Ok(parse_page(&atlas).into_iter().collect()) },
        PinnedOwnerPages { kind: "room".into(), id: "release".into(), result: Ok(parse_page(&release).into_iter().collect()) },
    ]
}

/// Open one page at its newest version, clearing any stale link or error.
pub fn open(s: &mut State, page: PinnedPageView) {
    s.pinned_page.version = page.versions.len().saturating_sub(1);
    s.pinned_page.page = Some(page);
    s.pinned_page.link_url = None;
    s.pinned_page.copied = false;
    s.pinned_page.error = None;
}

/// Open the page a server answer carries (a pin's or a list row's view).
pub fn open_value(s: &mut State, value: &Value) {
    if let Some(page) = parse_page(value) {
        open(s, page);
    }
}

pub fn close(s: &mut State) {
    s.pinned_page.page = None;
}

/// Read one page back from its owner's list: the read every change lands on, so
/// the dialog never shows a link or version the server did not answer.
fn reload(client: &awui_client::Client, page: &PinnedPageView) -> Result<PinnedPageView, String> {
    let value = client.team_pages(&page.owner_kind, &page.owner_id).map_err(|e| e.to_string())?;
    parse_pages(&value).into_iter().find(|row| row.render_id == page.render_id)
        .ok_or_else(|| "That page is not pinned here".to_string())
}

fn spawn(s: &mut State, what: &'static str, run: impl FnOnce(awui_client::Client, PinnedPageView) -> Result<Reply, String> + Send + 'static)
where Reply: Send {
    if s.pinned_page.busy.is_some() || s.pinned_page.rx.is_some() {
        return;
    }
    let (Some(client), Some(page)) = (client(s), s.pinned_page.page.clone()) else {
        s.pinned_page.error = Some("Pinned pages need a running server.".into());
        return;
    };
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let reply = run(client, page).unwrap_or_else(|error| match what {
            "unpin" => Reply::Unpinned(Err(error)),
            "share" => Reply::Shared(Err(error)),
            _ => Reply::Changed(Err(error)),
        });
        let _ = tx.send(reply);
    });
    s.pinned_page.rx = Some(rx);
    s.pinned_page.busy = Some(what);
    s.pinned_page.error = None;
}

/// Make one page guest link; its URL is kept for copying and the page is read back.
pub fn share(s: &mut State) {
    spawn(s, "share", |client, page| {
        let created = client.create_page_guest_link(&page.owner_kind, &page.owner_id, &page.render_id).map_err(|e| e.to_string())?;
        let url = created.get("url").and_then(Value::as_str).unwrap_or_default().to_string();
        let absolute = format!("{}{}", client.base().trim_end_matches('/'), url);
        Ok(Reply::Shared(Ok((absolute, reload(&client, &page).ok()))))
    });
}

/// Revoke one of the page's guest links, then read the page back.
pub fn revoke(s: &mut State, guest_id: &str) {
    let guest_id = guest_id.to_string();
    spawn(s, "revoke", move |client, page| {
        client.revoke_page_guest_link(&page.owner_kind, &page.owner_id, &page.render_id, &guest_id).map_err(|e| e.to_string())?;
        Ok(Reply::Changed(Ok(reload(&client, &page)?)))
    });
}

/// Unpin the page; the server revokes its guest links with it, and the Team list
/// is read again so the row goes with the pin.
pub fn unpin(s: &mut State) {
    spawn(s, "unpin", |client, page| {
        client.unpin_page(&page.owner_kind, &page.owner_id, &page.render_id).map_err(|e| e.to_string())?;
        Ok(Reply::Unpinned(Ok(())))
    });
}

/// Land a worker reply. Returns true when anything settled this frame.
pub fn poll(s: &mut State, tx: &mut rune::Tx) -> bool {
    let Some(rx) = &s.pinned_page.rx else { return false };
    let Ok(reply) = rx.try_recv() else {
        tx.wake_after(std::time::Duration::from_millis(16));
        return false;
    };
    s.pinned_page.rx = None;
    s.pinned_page.busy = None;
    match reply {
        Reply::Shared(Ok((url, page))) => {
            s.pinned_page.link_url = Some(url);
            s.pinned_page.copied = false;
            if let Some(page) = page {
                keep_version(s, page);
            }
        }
        Reply::Shared(Err(error)) | Reply::Changed(Err(error)) | Reply::Unpinned(Err(error)) => s.pinned_page.error = Some(error),
        Reply::Changed(Ok(page)) => keep_version(s, page),
        Reply::Unpinned(Ok(())) => {
            s.pinned_page.page = None;
            crate::team_ui::refresh(s);
        }
    }
    true
}

/// Take a refreshed page, holding the shown version where the page still has it.
fn keep_version(s: &mut State, page: PinnedPageView) {
    if !page.versions.is_empty() {
        s.pinned_page.version = s.pinned_page.version.min(page.versions.len() - 1);
    }
    s.pinned_page.page = Some(page);
    s.pinned_page.error = None;
}

/// The dialog's kit over the window's: the web's press-button boxes per
/// `ControlSize` (controls.css: `.btn-small` 28 px high, 10 a side, 13 px text;
/// `.btn` 34, 14, 13.5->14) at the theme's radius, so the kit's buttons measure
/// the web's dialog rows. The label ramps rise with the size.
fn dialog_kit(s: &State) -> rune_kit::Kit {
    let mut kit = s.kit.clone();
    kit.ty.ui_medium = TextStyle::new(14.0, 500.0).lh(20.0);
    kit.ty.small_medium = TextStyle::new(13.0, 500.0).lh(16.0);
    let m = |height, padding_x, radius| ButtonMetrics { height, padding_x, radius, icon: 14.0 };
    kit.metrics.button = Some(BySize {
        mini: m(28.0, 10.0, 8.0),
        small: m(28.0, 10.0, 8.0),
        regular: m(34.0, 14.0, 8.0),
        large: m(28.0, 14.0, 8.0),
        extra_large: m(36.0, 18.0, 10.0),
    });
    kit
}

fn small_button(kit: &rune_kit::Kit, key: String, label: &str, variant: ButtonVariant, disabled: bool, act: impl Fn(&mut State) + 'static) -> El {
    Button::new(label.to_string())
        .variant(variant)
        .control_size(ControlSize::Small)
        .disabled(disabled)
        .on_press(act)
        .build(kit)
        .key(key)
}

/// The Team list's pinned rows for one bot or room (`TeamPageList.tsx`): the
/// owner's error as an alert, its pages as rows under one "Pinned pages" list,
/// nothing while the list is empty or was never read.
pub fn team_rows(s: &State, kind: &str, id: &str) -> Option<El> {
    let t = &s.theme;
    let read = s.team.pages.iter().find(|row| row.kind == kind && row.id == id)?;
    match &read.result {
        Err(error) => Some(text(error.clone()).key(format!("team-pages-error-{kind}-{id}")).role("alert").font(theme::label()).color(t.warn).wrap().px(12.0).py(4.0)),
        Ok(pages) if pages.is_empty() => None,
        Ok(pages) => {
            let mut list = col().key(format!("team-pages-{kind}-{id}")).w_full().role("list").label("Pinned pages");
            for page in pages {
                let opened = page.clone();
                let row = row().key(format!("team-page-{}", page.render_id)).w_full().pl(18.0).h(30.0).gap(6.0).center_y()
                    .role("button").label(format!("Open pinned page {}", page.title)).focusable(true).hover(t.hover())
                    .on_press(move |s: &mut State| open(s, opened.clone()))
                    .child(el().size(5.0, 5.0).radius(2.5).fill(t.accent))
                    .child(text(page.title.clone()).font(theme::small()).color(t.text_2).truncate().grow(1.0).min_w(0.0))
                    .child(text(page_subline(page)).font(theme::label()).color(t.muted));
                list = list.child(row);
            }
            Some(list)
        }
    }
}

/// The page dialog, or `None` while closed. The body carries the header's 20 px
/// side inset and a 12 px top inset (the `guest_ui` pattern), so nothing sits
/// flush to the header rule.
pub fn dialog(s: &State, window: (f32, f32)) -> Option<El> {
    let page = s.pinned_page.page.as_ref()?;
    let t = &s.theme;
    let busy = s.pinned_page.busy.is_some();
    let version = s.pinned_page.version.min(page.versions.len() - 1);
    let current = &page.versions[version];
    let mut body = col().key("pinned-page-body").w_full().px(18.0).pb(18.0);
    body = body.child(text(format!("{} page", owner_words(&page.owner_kind))).font(theme::small()).color(t.muted).mb(12.0));
    // The version bar (`page-version-bar`): a left-aligned row with an 8 px gap,
    // Previous and Next beside the 12 px muted label — the web's disabled rules
    // (no version before the first, none after the newest) and wrap.
    let kit = dialog_kit(s);
    let mut bar = row().key("pinned-page-versions").w_full().gap(8.0).center_y().flex_wrap().role("group").label("Page versions").mb(10.0);
    let prev = Button::new("Previous").variant(ButtonVariant::Ghost).control_size(ControlSize::Small)
        .disabled(version == 0)
        .on_press(move |s: &mut State| { s.pinned_page.version = s.pinned_page.version.saturating_sub(1); })
        .build(&kit).key("pinned-page-prev").label("Previous page version");
    let next = Button::new("Next").variant(ButtonVariant::Ghost).control_size(ControlSize::Small)
        .disabled(version >= page.versions.len().saturating_sub(1))
        .on_press(move |s: &mut State| {
            if let Some(open) = &s.pinned_page.page {
                if s.pinned_page.version + 1 < open.versions.len() { s.pinned_page.version += 1; }
            }
        })
        .build(&kit).key("pinned-page-next").label("Next page version");
    bar = bar
        .child(prev)
        .child(text(version_words(page, version)).font(TextStyle::new(12.0, 400.0).lh(18.0)).color(t.muted))
        .child(next);
    body = body.child(bar);
    // The frame: the web's bordered 12 px box at the version's measured height,
    // its title centred — the native empty frame, keyed by version so a version
    // change fades in on the standard opacity transition.
    let frame_h = awui_view::rendered_page::empty_frame_height(
        current.height,
        current.heights.as_deref(),
        // The heights were measured at column widths, so the fallback interpolates
        // against this dialog's own content width, not the transcript's.
        (dialog::width(960.0, window) - 36.0).max(200.0) as f64,
    ) as f32;
    let inner = el().key(format!("pinned-page-frame-{}", current.id)).w_full().h(frame_h).center()
        .role("img").label(format!("{}, version {}", awui_view::rendered_page::page_title(&page.title), version + 1))
        .transition(Transition::opacity())
        .child(text(awui_view::rendered_page::page_title(&current.title)).key("pinned-page-frame-title").font(theme::small()).color(t.muted).px(12.0).truncate());
    body = body.child(el().key("pinned-page-frame-box").w_full().radius(12.0).clip_rounded(12.0).border(1.0, t.hairline()).fill(t.bg).child(inner));
    if let Some(url) = &s.pinned_page.link_url {
        let copied = s.pinned_page.copied;
        let copy_url = url.clone();
        body = body.child(
            // `page-guest-url`: 11.5 px words 4 px over a bordered field on the page colour, 10 px under the frame.
            col().key("pinned-page-link").w_full().gap(4.0).pt(10.0)
                .child(text("Guest link for 24 hours").font(theme::meta()).color(t.muted))
                .child(row().w_full().gap(8.0).center_y()
                    .child(row().grow(1.0).min_w(0.0).px(10.0).py(8.0).radius(8.0).fill(t.bg).border(1.0, t.hairline_strong()).role("textbox").label("Page guest URL").child(text(url.clone()).font(theme::meta()).color(t.text).truncate()))
                    .child(Button::new(if copied { "Copied" } else { "Copy link" })
                        .variant(ButtonVariant::Outline).control_size(ControlSize::Small).build(&kit).key("pinned-page-copy")
                        .on_press(move |s: &mut State, tx: &mut rune::Tx| { s.pinned_page.copied = true; tx.copy(copy_url.clone()); }))),
        );
    }
    if let Some(error) = &s.pinned_page.error {
        body = body.child(text(error.clone()).key("pinned-page-error").role("alert").font(theme::small()).color(t.danger).wrap());
    }
    body = body.child(
        row().key("pinned-page-actions").w_full().gap(8.0).center_y().pt(14.0)
            .child(rune::el().key("pinned-page-actions-grow").grow(1.0).min_w(0.0))
            .child(small_button(&kit, "pinned-page-unpin".to_string(), "Unpin page", ButtonVariant::Danger, busy, unpin))
            .child(small_button(&kit, "pinned-page-share".to_string(), "Share as guest link", ButtonVariant::Outline, busy, share)),
    );
    if !page.guests.is_empty() {
        // `page-guest-links`: a plain list of rows — text and its Revoke, no card
        // wash — each row as tall as its 28 px button.
        body = body.child(text("Guest links").font(theme::small()).color(t.muted).mt(14.0));
        for guest in &page.guests {
            let state = if guest.claimed { "Claimed" } else { "Unused" };
            let expires = expiry_words(guest.expires_at as i64, crate::wall_ms());
            let guest_id = guest.id.clone();
            body = body.child(
                row().key(format!("pinned-guest-{}", guest.id)).w_full().gap(8.0).center_y().pt(6.0)
                    .child(text(format!("{state}; {expires}")).font(theme::label()).color(t.muted).truncate().grow(1.0).min_w(0.0))
                    .child(small_button(&kit, format!("pinned-guest-revoke-{}", guest.id), "Revoke", ButtonVariant::Ghost, busy, move |s: &mut State| revoke(s, &guest_id))),
            );
        }
    }
    body = body.child(
        row().key("pinned-page-close-row").w_full().gap(8.0).center_y().pt(14.0)
            .child(rune::el().key("pinned-page-close-grow").grow(1.0).min_w(0.0))
            .child(Button::new("Close").variant(ButtonVariant::Outline).on_press(close).build(&kit).key("pinned-page-done").label("Close")),
    );
    Some(dialog::web_shell(s, "pinned-page", &page.title, 960.0, window, close, body))
}

/// The still's page (`pinned-page` scene): an open dialog over a bot chat, its
/// newest version shown with one claimed guest link and a fresh link to copy.
pub fn scene(s: &mut State) {
    // The still is the dark scheme (`pinned-page-light` re-schemes after); the
    // machine's own light preference must not decide the picture.
    s.theme = theme::Theme::dark();
    s.kit = crate::kit_for(&s.theme);
    s.session = Some(crate::session::Session::recorded("http://127.0.0.1:4783/", "chat-a", serde_json::json!({"chatId": "chat-a", "sessionId": "fake:chat-a"})));
    let value: Value = serde_json::json!({
        "owner": {"kind": "bot", "id": "atlas"},
        "renderId": "0123456789abcdef0123456789abcdef",
        "title": "Quarterly chart",
        "versions": [
            {"id": "0123456789abcdef0123456789abcdef", "title": "Quarterly chart", "height": 480.0, "at": 1.0, "source": "chat"},
            {"id": "fedcba9876543210fedcba9876543210", "title": "Quarterly chart", "height": 520.0, "heights": [[728.0, 520.0]], "at": 2.0, "source": "chat"}
        ],
        "createdAt": 1.0, "updatedAt": 2.0,
        "guests": [{"id": "pg1", "expiresAt": crate::wall_ms() + 82_800_000.0, "claimed": true}]
    });
    let page = parse_page(&value).expect("the scene page parses");
    open(s, page);
    s.pinned_page.link_url = Some("http://127.0.0.1:4783/page-guest/tok.en-1_x".into());
}
