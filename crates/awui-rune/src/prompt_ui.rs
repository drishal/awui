//! The saved prompts' manager (`SavedPromptsDialog.tsx`): the server's list on the left with a
//! filter, the picked prompt on the right to rename, rewrite, delete, or put into the message.
//! They live on the server, so every device sees the same ones; a `{{blank}}` is filled in when
//! the prompt is used (`#` in a composer, then Tab). One HTTP request is outstanding at a time and
//! its answer lands in `poll`; the cached list also feeds the composer's `#` menu.

use std::sync::mpsc::Receiver;

use rune::{El, TextEdit, col, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, TextInput};

use awui_view::prompt_blanks::{self, SavedPrompt};

use crate::dialog;
use crate::theme;
use crate::ui::{self, icon, icons};
use crate::State;

/// The manager's state. `list` is the server's list once read (`None` while loading); the editor
/// holds the picked prompt's name and text, or a new one's.
#[derive(Default)]
pub struct PromptState {
    pub open: bool,
    pub list: Option<Vec<SavedPrompt>>,
    pub filter: TextEdit,
    pub name: TextEdit,
    pub editor: TextEdit,
    pub selected: Option<String>,
    pub error: Option<String>,
    /// What is in flight: `"save"` or `"delete"` while its request runs.
    pub busy: Option<&'static str>,
    pub confirm_delete: bool,
    read: Option<Receiver<Result<Vec<SavedPrompt>, String>>>,
    reply: Option<Receiver<Result<(Option<SavedPrompt>, Vec<SavedPrompt>), String>>>,
}

fn demo_prompts() -> Vec<SavedPrompt> {
    vec![SavedPrompt { id: "demo-review".into(), name: "review".into(), text: "Review {{file}} and list its risks\nwith one-line fixes".into(), updated_at: 0.0 }]
}

fn client(s: &State) -> Option<awui_client::Client> {
    s.session.as_ref().map(|session| session.http_client())
}

fn parse_list(value: &serde_json::Value) -> Vec<SavedPrompt> {
    value.get("prompts").and_then(|rows| rows.as_array()).map(|rows| rows.iter().filter_map(|row| serde_json::from_value(row.clone()).ok()).collect()).unwrap_or_default()
}

/// Open the manager. `draft` starts a new prompt holding it (the stash menu's "Save the draft as
/// a prompt…", as the web's `managePrompts(draft)`); without one the first prompt is picked once
/// the list arrives, as the web's dialog picks on read.
pub fn open(s: &mut State, draft: Option<String>) {
    s.prompts.open = true;
    s.prompts.error = None;
    s.prompts.confirm_delete = false;
    if s.prompts.list.is_none() {
        s.prompts.list = s.mention.prompts.clone();
    }
    if let Some(text) = draft {
        s.prompts.selected = None;
        s.prompts.name = TextEdit::new("");
        s.prompts.editor = TextEdit::new(&text);
        s.prompts.editor.focused = true;
    }
}

/// The editor as the server's save body: a trimmed name and the text, plus the id when replacing.
fn body(s: &State) -> Option<serde_json::Value> {
    let name = s.prompts.name.text.trim();
    if name.is_empty() || s.prompts.editor.text.trim().is_empty() { return None; }
    let mut body = serde_json::json!({ "name": name, "text": s.prompts.editor.text });
    if let Some(id) = &s.prompts.selected { body["id"] = serde_json::json!(id); }
    Some(body)
}

fn valid(s: &State) -> bool { body(s).is_some() }

/// Whether the editor differs from the saved prompt it edits (a new prompt always does).
fn changed(s: &State) -> bool {
    let Some(id) = &s.prompts.selected else { return true };
    let Some(saved) = s.prompts.list.as_ref().and_then(|list| list.iter().find(|p| &p.id == id)) else { return true };
    saved.name != s.prompts.name.text.trim() || saved.text != s.prompts.editor.text
}

fn select(s: &mut State, prompt: &SavedPrompt) {
    s.prompts.selected = Some(prompt.id.clone());
    s.prompts.name = TextEdit::new(&prompt.name);
    s.prompts.editor = TextEdit::new(&prompt.text);
    s.prompts.error = None;
    s.prompts.confirm_delete = false;
}

/// Save through the server's route, then read its canonical list back (the web's `savePrompt`
/// reloads after saving, so other devices' edits land too).
pub fn save(s: &mut State) {
    if s.prompts.busy.is_some() { return; }
    let Some(body) = body(s) else {
        s.prompts.error = Some("Give the prompt a name and some text.".into());
        return;
    };
    let Some(client) = client(s) else {
        s.prompts.error = Some("Saved prompts need a running server.".into());
        return;
    };
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send((|| {
            let saved_value = client.save_prompt(&body).map_err(|e| e.to_string())?;
            let saved: SavedPrompt = serde_json::from_value(saved_value).map_err(|e| e.to_string())?;
            let list = parse_list(&client.saved_prompts().map_err(|e| e.to_string())?);
            Ok((Some(saved), list))
        })());
    });
    s.prompts.reply = Some(rx);
    s.prompts.busy = Some("save");
    s.prompts.error = None;
}

/// Delete the picked prompt, then read the list back. The two-step confirm lives in the buttons.
pub fn delete(s: &mut State) {
    if s.prompts.busy.is_some() { return; }
    let Some(id) = s.prompts.selected.clone() else { return };
    let Some(client) = client(s) else {
        s.prompts.error = Some("Saved prompts need a running server.".into());
        return;
    };
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send((|| {
            client.delete_prompt(&id).map_err(|e| e.to_string())?;
            let list = parse_list(&client.saved_prompts().map_err(|e| e.to_string())?);
            Ok((None, list))
        })());
    });
    s.prompts.reply = Some(rx);
    s.prompts.busy = Some("delete");
    s.prompts.confirm_delete = false;
    s.prompts.error = None;
}

/// Start the one list read when the manager is open or the composer's `#` menu is asking, and
/// land answers. Returns true when anything settled this frame.
pub fn poll(s: &mut State, tx: &mut rune::Tx) -> bool {
    let want = s.prompts.open || crate::mention_ui::menu_kind(s) == Some(crate::mention_ui::MenuKind::Prompt);
    if want && s.prompts.list.is_none() && s.mention.prompts.is_none() && s.prompts.read.is_none() {
        match client(s) {
            Some(client) => {
                let (send, recv) = std::sync::mpsc::channel();
                std::thread::spawn(move || {
                    let _ = send.send(client.saved_prompts().map(|value| parse_list(&value)).map_err(|e| e.to_string()));
                });
                s.prompts.read = Some(recv);
            }
            // No server (a fixture): the demo prompt lets stills and scripts see the menu.
            None => {
                let demo = demo_prompts();
                s.prompts.list = Some(demo.clone());
                s.mention.prompts = Some(demo);
            }
        }
    }
    let mut changed = false;
    if let Some(rx) = &s.prompts.read {
        if let Ok(result) = rx.try_recv() {
            s.prompts.read = None;
            changed = true;
            match result {
                Ok(list) => {
                    s.mention.prompts = Some(list.clone());
                    s.prompts.list = Some(list);
                }
                Err(error) => {
                    s.prompts.error = Some(error);
                    s.prompts.list = Some(Vec::new());
                    s.mention.prompts = Some(Vec::new());
                }
            }
        }
    }
    if let Some(rx) = &s.prompts.reply {
        if let Ok(result) = rx.try_recv() {
            s.prompts.reply = None;
            s.prompts.busy = None;
            changed = true;
            match result {
                Ok((saved, list)) => {
                    s.mention.prompts = Some(list.clone());
                    s.prompts.list = Some(list);
                    s.prompts.error = None;
                    match saved {
                        Some(prompt) => select(s, &prompt),
                        None => {
                            s.prompts.selected = None;
                            s.prompts.name = TextEdit::new("");
                            s.prompts.editor = TextEdit::new("");
                        }
                    }
                }
                Err(error) => s.prompts.error = Some(error),
            }
        }
    }
    // With nothing picked, the first prompt shows (the web picks it on read), unless the editor
    // already holds a new draft from "Save the draft as a prompt…".
    if s.prompts.open && s.prompts.selected.is_none() && s.prompts.name.text.trim().is_empty() && s.prompts.editor.text.trim().is_empty() {
        if let Some(first) = s.prompts.list.as_ref().and_then(|list| list.first().cloned()) {
            select(s, &first);
            changed = true;
        }
    }
    if s.prompts.read.is_some() || s.prompts.reply.is_some() {
        tx.wake_after(std::time::Duration::from_millis(16));
    }
    changed
}

/// Put text into the composer draft, after what is there (the web's `addToDraft`): a non-empty
/// draft keeps its words and gains the text below a blank line.
pub fn put_in_draft(s: &mut State, text: &str) {
    let current = s.draft.text.clone();
    let mut draft = if current.trim().is_empty() {
        rune::TextEdit::new(text)
    } else {
        rune::TextEdit::new(&format!("{}\n\n{}", current.trim_end(), text))
    };
    draft.focused = true;
    draft.set_caret(draft.text.len());
    s.draft = draft;
}

/// Put a saved prompt in as the whole draft, its first `{{blank}}` selected to type over (the
/// web's `insertPrompt`). Blank offsets are UTF-16 units; the editor counts bytes.
pub fn insert_picked(s: &mut State, prompt: &SavedPrompt) {
    let text = prompt.text.clone();
    let mut draft = TextEdit::new(&text);
    draft.focused = true;
    if let Some(blank) = prompt_blanks::blanks(&text).into_iter().next() {
        draft.set_selection(awui_view::strings::utf16_to_byte(&text, blank.start), awui_view::strings::utf16_to_byte(&text, blank.end));
    } else {
        draft.set_caret(text.len());
    }
    s.draft = draft;
}

/// The `#` menu's footer row: opens this manager (the web's "Manage saved prompts…" button).
pub fn manage_footer(s: &State) -> El {
    let t = &s.theme;
    let r = row()
        .key("manage-saved-prompts")
        .w_full()
        .min_h(32.0)
        .px(12.0)
        .gap(8.0)
        .center_y()
        .radius(8.0)
        .role("menuitem")
        .label("Manage saved prompts…")
        .focusable(true)
        .hover(t.hover())
        .on_press(|s: &mut State| {
            s.mention.dismissed = true;
            open(s, None);
        })
        .child(icon("manage-lead", icons::PLAN, 13.0, t.muted))
        .child(text("Manage saved prompts…").font(theme::small()).color(t.text_2));
    crate::ripple::row(r, "manage-saved-prompts", 8.0, t.text, 0.16)
}

/// The prompt as it will read, its blanks as chips (the web's `Preview`): one row per line, plain
/// runs as text and each blank as a dashed-pill chip naming its label.
fn preview(s: &State) -> El {
    let t = &s.theme;
    let body_text = s.prompts.editor.text.clone();
    let mut lines = col().key("prompt-preview").w_full().gap(2.0).px(12.0).py(10.0).radius(10.0).fill(t.card());
    for line in body_text.split('\n') {
        let mut row_el = row().w_full().gap(2.0).center_y();
        let mut at = 0;
        for blank in prompt_blanks::blanks(line) {
            if blank.start > at {
                // A run before a chip keeps its natural width, so the chips sit inside the
                // sentence instead of being spread by every run growing alike.
                row_el = row_el.child(text(awui_view::strings::utf16_slice(line, at, blank.start)).font(theme::small()).color(t.text).wrap().min_w(0.0));
            }
            let label = if blank.label.is_empty() { "…".to_string() } else { blank.label.clone() };
            row_el = row_el.child(
                text(label)
                    .font(theme::label())
                    .color(t.accent)
                    .px(8.0)
                    .radius(999.0)
                    .fill(t.accent.alpha(0.12))
                    .border(1.0, t.accent.alpha(0.6)),
            );
            at = blank.end;
        }
        if at < awui_view::strings::utf16_len(line) {
            row_el = row_el.child(text(awui_view::strings::utf16_slice(line, at, awui_view::strings::utf16_len(line))).font(theme::small()).color(t.text).wrap().grow(1.0).min_w(0.0));
        }
        lines = lines.child(row_el);
    }
    lines
}

/// The manager dialog, or `None` while closed. Wide screens put the list beside the editor
/// (200–260 px, gap 18); narrow ones stack it above (the web's 640 px breakpoint).
pub fn dialog(s: &State, window: (f32, f32)) -> Option<El> {
    if !s.prompts.open { return None; }
    let t = &s.theme;
    let all: Vec<SavedPrompt> = s.prompts.list.clone().unwrap_or_default();
    let refs: Vec<&SavedPrompt> = all.iter().collect();
    let filtered = prompt_blanks::match_prompts(&refs, s.prompts.filter.text.trim());
    let mut list = col().key("prompt-list").w_full().gap(2.0);
    if filtered.is_empty() {
        let message = if s.prompts.list.is_none() {
            "Loading…"
        } else if s.prompts.filter.text.trim().is_empty() {
            "None yet"
        } else {
            "Nothing matches"
        };
        list = list.child(text(message).font(theme::small()).color(t.muted).px(9.0).py(10.0));
    }
    for (i, prompt) in filtered.iter().enumerate() {
        let selected = s.prompts.selected.as_deref() == Some(prompt.id.as_str());
        let picked = (*prompt).clone();
        list = list.child(
            col()
                .key(format!("saved-prompt-{i}"))
                .w_full()
                .px(9.0)
                .py(7.0)
                .gap(2.0)
                .radius(8.0)
                .fill(if selected { t.accent.alpha(0.13) } else { t.card().alpha(0.0) })
                .hover(t.hover())
                .role("button")
                .label(format!("#{} {}", prompt.name, prompt_blanks::prompt_gist(prompt)))
                .focusable(true)
                .on_press(move |s: &mut State| select(s, &picked))
                .child(text(format!("#{}", prompt.name)).font(theme::small()).color(t.text))
                .child(text(prompt_blanks::prompt_gist(prompt)).font(theme::label()).color(t.muted).truncate().min_w(0.0)),
        );
    }
    let filter = TextInput::new(&s.prompts.filter).label("Filter saved prompts").placeholder("Filter").width(None).on_edit(|s: &mut State| &mut s.prompts.filter).build(&s.kit).key("prompt-filter");
    let side = col()
        .key("prompts-side")
        .w_full()
        .gap(6.0)
        .child(row().w_full().gap(6.0).center_y()
            .child(filter.grow(1.0).min_w(0.0))
            .child(ui::icon_button("prompt-new", icons::PLUS, "New prompt", t.muted, t).on_press(|s: &mut State| {
                s.prompts.selected = None;
                s.prompts.name = TextEdit::new("");
                s.prompts.editor = TextEdit::new("");
                s.prompts.error = None;
                s.prompts.confirm_delete = false;
            })))
        .child(list);

    let blank_count = prompt_blanks::blanks(&s.prompts.editor.text).len();
    let name_now = s.prompts.name.text.trim().to_string();
    let mut form = col().key("prompts-editor").w_full().gap(12.0);
    form = form
        .child(text("Name").font(theme::label()).color(t.muted))
        .child(TextInput::new(&s.prompts.name).label("Name").placeholder("review").width(None).on_edit(|s: &mut State| &mut s.prompts.name).build(&s.kit).key("prompt-name"))
        .child(text("Prompt").font(theme::label()).color(t.muted))
        .child(TextInput::new(&s.prompts.editor).label("Prompt").placeholder("Review {{file}} for {{what to look for}}, and list what to fix first.").width(None).on_edit(|s: &mut State| &mut s.prompts.editor).build(&s.kit).key("prompt-editor"));
    let hint = format!(
        "Write {{name}} where something is filled in each time: #{} in a composer puts the prompt in with the first blank selected, and Tab goes to the next.{}",
        if name_now.is_empty() { "name" } else { &name_now },
        if blank_count > 0 { format!(" This one has {blank_count} {}.", if blank_count == 1 { "blank" } else { "blanks" }) } else { String::new() }
    );
    form = form.child(row().w_full().gap(6.0).child(icon("hint-lead", icons::PLAN, 12.0, t.accent)).child(text(hint).font(theme::label()).color(t.muted).wrap().grow(1.0).min_w(0.0)));
    if blank_count > 0 {
        form = form.child(preview(s));
    }
    if let Some(error) = &s.prompts.error {
        form = form.child(text(error.clone()).font(theme::small()).color(t.danger).wrap());
    }
    let narrow = window.0 < 640.0;
    let mut actions = row().key("prompts-actions").w_full().gap(8.0).center_y();
    if s.prompts.selected.is_some() {
        let label = if s.prompts.confirm_delete {
            "Confirm delete".to_string()
        } else {
            format!("Delete the prompt \"{}\"", if name_now.is_empty() { "prompt" } else { &name_now })
        };
        let delete_button = Button::new(label)
            .variant(ButtonVariant::Ghost)
            .control_size(ControlSize::Small)
            .disabled(s.prompts.busy.is_some())
            .on_press(|s: &mut State| {
                if s.prompts.confirm_delete { delete(s); } else { s.prompts.confirm_delete = true; }
            })
            .build(&s.kit)
            .key("prompt-delete");
        // At phone width the three actions cannot share one row: Delete gets its own line
        // above them, left-aligned as the web's margin-right:auto places it.
        if narrow {
            form = form.child(row().key("prompts-delete-row").w_full().child(delete_button));
        } else {
            actions = actions.child(delete_button);
        }
    }
    let draft_text = s.prompts.editor.text.clone();
    actions = actions
        .child(el_grow())
        .child(
            Button::new("Put in the message")
                .variant(ButtonVariant::Outline)
                .control_size(ControlSize::Small)
                .disabled(draft_text.trim().is_empty())
                .on_press(move |s: &mut State| {
                    put_in_draft(s, &draft_text);
                    s.prompts.open = false;
                })
                .build(&s.kit)
                .key("prompt-insert"),
        )
        .child(
            Button::new(if s.prompts.busy == Some("save") {
                "Saving…"
            } else if s.prompts.selected.is_some() {
                if changed(s) { "Save" } else { "Saved" }
            } else {
                "Save prompt"
            })
                .variant(ButtonVariant::Contrast)
                .control_size(ControlSize::Small)
                .disabled(!valid(s) || !changed(s) || s.prompts.busy.is_some())
                .on_press(save)
                .build(&s.kit)
                .key("prompt-save"),
        );
    form = form.child(actions);

    let body = if window.0 < 640.0 {
        col().key("prompts-layout").w_full().gap(18.0).px(12.0).pt(12.0).pb(12.0).child(side).child(ui::hairline(t)).child(form)
    } else {
        row()
            .key("prompts-layout")
            .w_full()
            .gap(18.0)
            .px(12.0)
            .pt(12.0)
            .pb(12.0)
            .child(side.w(240.0).shrink())
            .child(form.grow(1.0).min_w(0.0))
    };
    Some(dialog::shell(s, "saved-prompts", "Saved prompts", 860.0, window, |s: &mut State| s.prompts.open = false, body))
}

fn el_grow() -> El {
    rune::el().key("prompts-actions-grow").grow(1.0).min_w(0.0)
}
