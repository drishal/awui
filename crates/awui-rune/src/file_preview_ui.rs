//! A file link's hover preview (`FileLink.tsx`, `FilePreview.tsx`, `hover-card.ts`): resting the
//! pointer 450 ms on a read's file link shows its first 12 lines in a card below the link, read
//! through the file viewer's own confined route and cached 30 s (100 entries). Leaving or pressing
//! the link hides it. The card never takes the pointer (`hover_passes_below`).

use rune::{El, Transition, col, el, row, text};

use crate::{State, theme};

pub const PREVIEW_LINES: usize = 12;
pub const REST_S: f64 = 0.45;
pub const FRESH_S: f64 = 30.0;
pub const CACHE_MAX: usize = 100;

#[derive(Default)]
pub struct FilePreviewState {
    /// The anchor resting so far: (anchor key, path, rested-at seconds).
    pub rest: Option<(String, String, f64)>,
    /// The anchor whose card is up: (anchor key, path).
    pub shown: Option<(String, String)>,
    /// (cache key = workspace + path, read-at seconds, view or nothing when unreadable).
    pub cache: Vec<(String, f64, Option<awui_client::FileView>)>,
    seq: u64,
    pending: Option<String>,
    rx: Option<std::sync::mpsc::Receiver<(u64, String, Option<awui_client::FileView>)>>,
}

fn cache_key(workspace: &str, path: &str) -> String { format!("{workspace}\0{path}") }

/// The pointer entered or left an anchor (`FileLink`'s mouse rest; a press hides for good).
pub fn hover(s: &mut State, anchor: &str, path: &str, inside: bool) {
    let p = &mut s.file_preview;
    if inside {
        if p.shown.as_ref().is_some_and(|(key, _)| key == anchor) || p.rest.as_ref().is_some_and(|(key, _, _)| key == anchor) {
            return;
        }
        p.rest = Some((anchor.to_string(), path.to_string(), s.now));
        p.shown = None;
    } else {
        if p.rest.as_ref().is_some_and(|(key, _, _)| key == anchor) { p.rest = None; }
        if p.shown.as_ref().is_some_and(|(key, _)| key == anchor) { p.shown = None; }
    }
}

/// A press on the link hides its card (the web's `onPointerDown`/`onClick` hide).
pub fn hide(s: &mut State, anchor: &str) {
    let p = &mut s.file_preview;
    if p.rest.as_ref().is_some_and(|(key, _, _)| key == anchor) { p.rest = None; }
    if p.shown.as_ref().is_some_and(|(key, _)| key == anchor) { p.shown = None; }
}

fn cached<'a>(s: &'a State, workspace: &str, path: &str) -> Option<&'a (String, f64, Option<awui_client::FileView>)> {
    let key = cache_key(workspace, path);
    s.file_preview.cache.iter().find(|(known, at, _)| known == &key && s.now - *at < FRESH_S)
}

/// Fold the rest clock and the read worker into state. Starts the confined read once the pointer
/// has rested, reusing a fresh cache entry.
pub fn poll(s: &mut State, tx: &mut rune::Tx) -> bool {
    let mut changed = false;
    if let Some(rx) = &s.file_preview.rx {
        match rx.try_recv() {
            Ok((seq, key, view)) if seq == s.file_preview.seq => {
                s.file_preview.rx = None;
                s.file_preview.pending = None;
                let at = s.now;
                if let Some(entry) = s.file_preview.cache.iter_mut().find(|(known, _, _)| known == &key) {
                    entry.1 = at;
                    entry.2 = view;
                } else {
                    s.file_preview.cache.push((key, at, view));
                    while s.file_preview.cache.len() > CACHE_MAX { s.file_preview.cache.remove(0); }
                }
                changed = true;
            }
            Ok(_) => { s.file_preview.rx = None; s.file_preview.pending = None; }
            Err(_) => tx.wake_after(std::time::Duration::from_millis(16)),
        }
    }
    if s.file_preview.shown.is_none() {
        if let Some((anchor, path, since)) = s.file_preview.rest.clone() {
            if s.now - since >= REST_S {
                s.file_preview.shown = Some((anchor, path.clone()));
                s.file_preview.rest = None;
                changed = true;
                let workspace = s.session.as_ref().and_then(|session| session.file_client()).map(|(_, ws)| ws).unwrap_or_default();
                let key = cache_key(&workspace, &path);
                if cached(s, &workspace, &path).is_none() && s.file_preview.pending.as_deref() != Some(key.as_str()) {
                    if let Some((client, ws)) = s.session.as_ref().and_then(|session| session.file_client()) {
                        s.file_preview.seq = s.file_preview.seq.wrapping_add(1);
                        let seq = s.file_preview.seq;
                        let (worker, rx) = std::sync::mpsc::channel();
                        s.file_preview.rx = Some(rx);
                        s.file_preview.pending = Some(key.clone());
                        let wanted = path.clone();
                        std::thread::spawn(move || {
                            let view = client.project_file_view(&ws, &wanted).ok();
                            let _ = worker.send((seq, key, view));
                        });
                        tx.wake_after(std::time::Duration::from_millis(16));
                    } else {
                        // No server (a scene or fixture): the cached entry a scene seeded stands in.
                        let _ = &path;
                    }
                }
            } else {
                tx.wake_after(std::time::Duration::from_millis(16));
            }
        }
    }
    changed
}

fn bytes(n: u64) -> String {
    if n < 1024 { format!("{n} B") }
    else if n < 1024 * 1024 { format!("{:.1} KB", n as f64 / 1024.0) }
    else { format!("{:.1} MB", n as f64 / 1024.0 / 1024.0) }
}

fn meta(view: &awui_client::FileView) -> String {
    if view.binary { bytes(view.size) }
    else { format!("{} {} · {}", view.lines, if view.lines == 1 { "line" } else { "lines" }, bytes(view.size)) }
}

/// The card under its anchor, clamped inside the window (`placeCard`'s "below"). Nothing shows
/// until the read answers, and nothing at all for a file that cannot be read.
pub fn preview(s: &State) -> Option<El> {
    let (anchor_key, path) = s.file_preview.shown.clone()?;
    let workspace = s.session.as_ref().and_then(|session| session.file_client()).map(|(_, ws)| ws).unwrap_or_default();
    let view = cached(s, &workspace, &path)?.2.clone()?;
    let t = &s.theme;
    let shown_text = if view.binary { None } else { Some(view.text.clone().unwrap_or_default()) };
    let first: Vec<String> = shown_text.as_deref().map(|text| text.split('\n').take(PREVIEW_LINES).map(str::to_string).collect()).unwrap_or_default();
    let mut card = col().key("file-preview-card").w_full().self_start().radius(10.0).clip_rounded(10.0).fill(t.card()).border(1.0, t.hairline_strong())
        .shadow(8.0, 24.0, t.bg.alpha(0.55))
        .role("tooltip").label(format!("Preview of {}", view.path)).hover_passes_below()
        .transition(Transition::opacity()).transition_motion(theme::ENTER, rune::Anim::INSTANT)
        .child(row().key("file-preview-head").w_full().px(12.0).pt(8.0).pb(6.0).gap(12.0).center_y()
            .child(text(view.path.clone()).key("file-preview-path").font(theme::mono_target()).color(t.text).truncate().grow(1.0).min_w(0.0))
            .child(text(meta(&view)).key("file-preview-meta").font(theme::label()).color(t.muted)))
        .child(el().key("file-preview-rule").w_full().h(1.0).fill(t.hairline()));
    if view.binary {
        card = card.child(text("Binary file").key("file-preview-note").font(theme::small()).color(t.muted).px(12.0).pt(8.0).pb(6.0));
    } else if shown_text.as_deref() == Some("") {
        card = card.child(text("Empty file").key("file-preview-note").font(theme::small()).color(t.muted).px(12.0).pt(8.0).pb(6.0));
    } else {
        let mut code = col().key("file-preview-code").w_full().px(12.0).pt(6.0).pb(10.0);
        for (i, line) in first.iter().enumerate() {
            let line = if line.is_empty() { " ".to_string() } else { line.clone() };
            code = code.child(text(line).key(format!("file-preview-line-{i}")).font(theme::mono_small_plain()).color(t.text_2).truncate());
        }
        card = card.child(code);
    }
    // A window read: the link sits in the scrolled transcript, which a plain layout read ignores.
    let anchor = rune::memo::window_layout_with(&anchor_key, |r| r)?;
    let root = rune::memo::layout_with("root", |r| r).unwrap_or([0.0, 0.0, 1280.0, 800.0]);
    let last = rune::memo::layout_with("file-preview-card", |r| r);
    let est_h = last.map_or(40.0 + first.len() as f32 * 17.0, |r| r[3]);
    let w = 460.0_f32.min((root[2] - 16.0).max(160.0));
    let x = anchor[0].clamp(root[0] + 8.0, (root[0] + root[2] - 8.0 - w).max(root[0] + 8.0));
    let under = anchor[1] + anchor[3] + 6.0;
    let y = if under + est_h <= root[1] + root[3] - 8.0 { under } else { (anchor[1] - est_h - 6.0).max(root[1] + 8.0) };
    Some(el().key("file-preview").absolute(x, y).w(w).h(est_h.max(60.0)).hover_passes_below().child(card))
}

/// The scene: the recorded show-5 read's link rested, its card seeded from the cache a read filled.
pub fn scene(s: &mut State) {
    s.load_record(include_str!("../../../tests/fixtures/chats/showcase.json"));
    for turn in &mut s.turns {
        if let Some(process) = &mut turn.process {
            for step in &mut process.steps {
                if let crate::model::Step::Tool(call) = step {
                    if call.id == "show-5" {
                        s.open.insert(format!("proc-{}", process.id));
                        s.open.insert("call-show-5".to_string());
                    }
                }
            }
        }
    }
    let source: String = (1..=16).map(|i| format!("// src/net.ts line {i}\n")).collect();
    s.file_preview.cache.push((cache_key("", "src/net.ts"), s.now, Some(awui_client::FileView { path: "src/net.ts".into(), size: source.len() as u64, text: Some(source), binary: false, truncated: false, lines: 16 })));
    s.file_preview.shown = Some(("file-link-show-5".into(), "src/net.ts".into()));
}
