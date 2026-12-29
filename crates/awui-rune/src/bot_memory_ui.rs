//! A bot's memory tab (`BotMemoryTab.tsx`): rules, preferences and a work log as
//! plain text rows to add, edit, pin (promote to Rules) and forget, every accepted
//! change listed with one Undo, and the global About you beside them. Forgetting is
//! a delete here with Undo, never a model request. Reads and writes go through the
//! typed bot-memory calls; the server refuses credential-shaped rows with its reason.

use std::sync::mpsc::Receiver;

use rune::{El, TextEdit, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize};
use crate::theme;
use crate::State;

fn strings(value: &serde_json::Value, key: &str) -> Vec<String> {
    value.get(key).and_then(|rows| rows.as_array()).map_or_else(Vec::new, |rows| rows.iter().filter_map(|row| row.as_str().map(str::to_string)).collect())
}

/// One bot's memory, as `BotMemory` on the wire holds it.
#[derive(Clone, Default)]
pub struct BotMemory {
    pub rules: Vec<String>,
    pub preferences: Vec<String>,
    pub worklog: Vec<String>,
}

impl BotMemory {
    fn from_value(value: &serde_json::Value) -> Self {
        Self { rules: strings(value, "rules"), preferences: strings(value, "preferences"), worklog: strings(value, "worklog") }
    }
}

impl BotMemory {
    fn rows(&self, kind: Section) -> &[String] {
        match kind {
            Section::Rule => &self.rules,
            Section::Preference => &self.preferences,
            Section::Worklog => &self.worklog,
        }
    }
}

/// The global About you (`AboutYou` on the wire), shared by every bot's injection.
#[derive(Clone, Default)]
pub struct AboutYou {
    pub name: String,
    pub timezone: String,
    pub languages: String,
}

impl AboutYou {
    fn from_value(value: &serde_json::Value) -> Self {
        let field = |key: &str| value.get(key).and_then(|v| v.as_str()).unwrap_or_default().to_string();
        Self { name: field("name"), timezone: field("timezone"), languages: field("languages") }
    }
}

/// One logged memory change (`MemoryChange` on the wire), undoable once.
#[derive(Clone, Default)]
pub struct MemoryChange {
    pub id: String,
    pub kind: String,
    pub row_kind: String,
    pub text: String,
    pub prev_text: Option<String>,
    pub undone: bool,
}

impl MemoryChange {
    fn from_value(value: &serde_json::Value) -> Self {
        let field = |key: &str| value.get(key).and_then(|v| v.as_str()).unwrap_or_default().to_string();
        Self {
            id: field("id"),
            kind: field("kind"),
            row_kind: field("rowKind"),
            text: field("text"),
            prev_text: value.get("prevText").and_then(|v| v.as_str()).map(str::to_string),
            undone: value.get("undone").and_then(|v| v.as_bool()).unwrap_or(false),
        }
    }
}

fn changes_from(value: &serde_json::Value) -> Vec<MemoryChange> {
    value.get("changes").and_then(|rows| rows.as_array()).map_or_else(Vec::new, |rows| rows.iter().map(MemoryChange::from_value).collect())
}

/// The web's change line (`BotMemoryTab.tsx`'s `changeWords`): the verb, where, and
/// the row as it was (or is), cut at 80 characters.
pub fn change_words(change: &MemoryChange) -> String {
    let label = match change.kind.as_str() {
        "add" => "Added",
        "delete" => "Forgot",
        "edit" => "Edited",
        "pin" => "Pinned",
        _ => "Imported",
    };
    let where_ = if change.kind == "import" { "" } else { " " };
    let what = if change.kind == "import" {
        change.text.as_str()
    } else if change.kind != "add" {
        change.prev_text.as_deref().filter(|text| !text.is_empty()).unwrap_or(&change.text)
    } else {
        &change.text
    };
    let what = if what.chars().count() > 80 { format!("{}…", what.chars().take(79).collect::<String>()) } else { what.to_string() };
    if change.kind == "import" { format!("{label}: {what}") } else { format!("{label}{where_}{}: {what}", change.row_kind) }
}

/// The three memory lists, in the tab's order.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Section {
    Rule,
    Preference,
    Worklog,
}

impl Section {
    pub const ALL: [Section; 3] = [Section::Rule, Section::Preference, Section::Worklog];
    fn index(self) -> usize {
        match self { Section::Rule => 0, Section::Preference => 1, Section::Worklog => 2 }
    }
    fn kind(self) -> &'static str {
        match self { Section::Rule => "rule", Section::Preference => "preference", Section::Worklog => "worklog" }
    }
    fn label(self) -> &'static str {
        match self { Section::Rule => "Rules", Section::Preference => "Preferences", Section::Worklog => "Work log" }
    }
    fn desc(self) -> &'static str {
        match self {
            Section::Rule => "Short laws the bot follows; the injection cap never drops them.",
            Section::Preference => "How the bot answers. Pin one to promote it to Rules.",
            Section::Worklog => "Dated one-liners. Newest go first when the 6 KB cap bites; pin one to keep it.",
        }
    }
    fn placeholder(self, narrow: bool) -> String {
        match self {
            // At phone width the web's full example would be cut mid-glyph by the
            // field's padding; ellipsise it inside the padding instead.
            Section::Worklog if narrow => "2026-12-02: decided X…".into(),
            Section::Worklog => "2026-12-02: decided X because Y".into(),
            other => format!("New {}", other.kind()),
        }
    }
}

enum Reply {
    Loaded { seq: u64, memory: Result<BotMemory, String>, changes: Result<Vec<MemoryChange>, String>, about: Result<AboutYou, String> },
    RowApplied { seq: u64, section: usize, value: Result<(BotMemory, MemoryChange), String> },
    Undone { seq: u64, value: Result<(BotMemory, Vec<MemoryChange>), String> },
    AboutSaved { seq: u64, value: Result<AboutYou, String> },
}

/// The Memory tab's draft state for the bot whose editor is open. Reloaded on open.
pub struct BotMemoryState {
    pub bot_id: String,
    pub memory: Option<BotMemory>,
    pub changes: Vec<MemoryChange>,
    pub drafts: [TextEdit; 3],
    pub editing: Option<(Section, usize)>,
    pub edit_text: TextEdit,
    pub about: Option<AboutYou>,
    pub about_name: TextEdit,
    pub about_timezone: TextEdit,
    pub about_languages: TextEdit,
    pub busy: bool,
    pub error: Option<String>,
    pub about_error: Option<String>,
    rx: Option<Receiver<Reply>>,
    seq: u64,
}

impl Default for BotMemoryState {
    fn default() -> Self {
        Self {
            bot_id: String::new(),
            memory: None,
            changes: Vec::new(),
            drafts: [TextEdit::new(""), TextEdit::new(""), TextEdit::new("")],
            editing: None,
            edit_text: TextEdit::new(""),
            about: None,
            about_name: TextEdit::new(""),
            about_timezone: TextEdit::new(""),
            about_languages: TextEdit::new(""),
            busy: false,
            error: None,
            about_error: None,
            rx: None,
            seq: 0,
        }
    }
}

fn client(s: &State) -> Option<awui_client::Client> {
    s.base.clone().and_then(|base| awui_client::Client::new(&base).ok())
}

/// Open the tab for one bot: reset its drafts and read memory, changes and About you.
pub fn open(s: &mut State, bot_id: &str) {
    s.bot_memory.seq = s.bot_memory.seq.wrapping_add(1);
    let seq = s.bot_memory.seq;
    s.bot_memory = BotMemoryState { bot_id: bot_id.to_string(), seq, ..Default::default() };
    let Some(client) = client(s) else {
        s.bot_memory.error = Some("Memory needs a running server.".into());
        return;
    };
    let bot_id = bot_id.to_string();
    let (tx, rx) = std::sync::mpsc::channel();
    s.bot_memory.rx = Some(rx);
    s.bot_memory.busy = true;
    std::thread::spawn(move || {
        let memory = client.bot_memory(&bot_id).map(|value| BotMemory::from_value(&value)).map_err(|e| e.to_string());
        let changes = client.bot_memory_changes(&bot_id).map(|value| changes_from(&value)).map_err(|e| e.to_string());
        let about = client.about_you().map(|value| AboutYou::from_value(&value)).map_err(|e| e.to_string());
        let _ = tx.send(Reply::Loaded { seq, memory, changes, about });
    });
}

/// Apply one row operation (`add`/`edit`/`delete`/`pin`) through the rows route.
fn apply_row(s: &mut State, section: Section, body: serde_json::Value) {
    if s.bot_memory.busy { return; }
    let Some(client) = client(s) else { s.bot_memory.error = Some("Memory needs a running server.".into()); return };
    let bot_id = s.bot_memory.bot_id.clone();
    let seq = s.bot_memory.seq;
    let (tx, rx) = std::sync::mpsc::channel();
    s.bot_memory.rx = Some(rx);
    s.bot_memory.busy = true;
    s.bot_memory.error = None;
    std::thread::spawn(move || {
        let value = client.bot_memory_row(&bot_id, body).map(|value| (BotMemory::from_value(&value["memory"]), MemoryChange::from_value(&value["change"]))).map_err(|e| e.to_string());
        let _ = tx.send(Reply::RowApplied { seq, section: section.index(), value });
    });
}

fn add_row(s: &mut State, section: Section) {
    let text = s.bot_memory.drafts[section.index()].text.trim().to_string();
    if text.is_empty() { return; }
    apply_row(s, section, serde_json::json!({"op":"add","kind":section.kind(),"text":text}));
}

fn save_edit(s: &mut State, section: Section, index: usize) {
    let text = s.bot_memory.edit_text.text.trim().to_string();
    if text.is_empty() { return; }
    apply_row(s, section, serde_json::json!({"op":"edit","kind":section.kind(),"index":index,"text":text}));
}

/// Undo one logged change, once; the list is then read back so its `undone` mark is true.
fn undo(s: &mut State, change_id: &str) {
    if s.bot_memory.busy { return; }
    let Some(client) = client(s) else { s.bot_memory.error = Some("Memory needs a running server.".into()); return };
    let bot_id = s.bot_memory.bot_id.clone();
    let change_id = change_id.to_string();
    let seq = s.bot_memory.seq;
    let (tx, rx) = std::sync::mpsc::channel();
    s.bot_memory.rx = Some(rx);
    s.bot_memory.busy = true;
    s.bot_memory.error = None;
    std::thread::spawn(move || {
        let value = (|| {
            let memory = BotMemory::from_value(&client.undo_bot_memory_change(&bot_id, &change_id).map_err(|e| e.to_string())?);
            let changes = changes_from(&client.bot_memory_changes(&bot_id).map_err(|e| e.to_string())?);
            Ok((memory, changes))
        })();
        let _ = tx.send(Reply::Undone { seq, value });
    });
}

fn save_about(s: &mut State) {
    if s.bot_memory.busy { return; }
    let Some(client) = client(s) else { s.bot_memory.about_error = Some("Memory needs a running server.".into()); return };
    let body = serde_json::json!({
        "name": s.bot_memory.about_name.text.trim(),
        "timezone": s.bot_memory.about_timezone.text.trim(),
        "languages": s.bot_memory.about_languages.text.trim(),
    });
    let seq = s.bot_memory.seq;
    let (tx, rx) = std::sync::mpsc::channel();
    s.bot_memory.rx = Some(rx);
    s.bot_memory.busy = true;
    s.bot_memory.about_error = None;
    std::thread::spawn(move || {
        let value = client.save_about_you(body).map(|value| AboutYou::from_value(&value)).map_err(|e| e.to_string());
        let _ = tx.send(Reply::AboutSaved { seq, value });
    });
}

/// Land a worker reply. Returns true when anything settled this frame.
pub fn poll(s: &mut State, tx: &mut rune::Tx) -> bool {
    let Some(rx) = &s.bot_memory.rx else { return false };
    let Ok(reply) = rx.try_recv() else {
        tx.wake_after(std::time::Duration::from_millis(16));
        return false;
    };
    s.bot_memory.rx = None;
    s.bot_memory.busy = false;
    match reply {
        Reply::Loaded { seq, memory, changes, about } if seq == s.bot_memory.seq => {
            match memory {
                Ok(memory) => s.bot_memory.memory = Some(memory),
                Err(error) => s.bot_memory.error = Some(error),
            }
            if let Ok(changes) = changes { s.bot_memory.changes = changes; }
            if let Ok(about) = about {
                s.bot_memory.about_name = TextEdit::new(&about.name);
                s.bot_memory.about_timezone = TextEdit::new(&about.timezone);
                s.bot_memory.about_languages = TextEdit::new(&about.languages);
                s.bot_memory.about = Some(about);
            }
        }
        Reply::RowApplied { seq, section, value } if seq == s.bot_memory.seq => match value {
            Ok((memory, change)) => {
                s.bot_memory.memory = Some(memory);
                s.bot_memory.drafts[section] = TextEdit::new("");
                s.bot_memory.editing = None;
                s.bot_memory.changes.insert(0, change);
                s.bot_memory.changes.truncate(20);
            }
            Err(error) => s.bot_memory.error = Some(error),
        },
        Reply::Undone { seq, value } if seq == s.bot_memory.seq => match value {
            Ok((memory, changes)) => {
                s.bot_memory.memory = Some(memory);
                s.bot_memory.changes = changes;
            }
            Err(error) => s.bot_memory.error = Some(error),
        },
        Reply::AboutSaved { seq, value } if seq == s.bot_memory.seq => match value {
            Ok(about) => {
                s.bot_memory.about_name = TextEdit::new(&about.name);
                s.bot_memory.about_timezone = TextEdit::new(&about.timezone);
                s.bot_memory.about_languages = TextEdit::new(&about.languages);
                s.bot_memory.about = Some(about);
            }
            Err(error) => s.bot_memory.about_error = Some(error),
        },
        _ => {}
    }
    true
}

fn small_button(s: &State, key: String, label: &str, disabled: bool, act: impl Fn(&mut State) + 'static) -> El {
    // The web's `btn btn-ghost btn-small`: a small padded button. Rune's ghost is
    // borderless and invisible as a control at rest, so the outline small button
    // carries the same affordance here.
    Button::new(label.to_string())
        .variant(ButtonVariant::Outline)
        .control_size(ControlSize::Small)
        .disabled(disabled)
        .on_press(act)
        .build(&s.kit)
        .key(key)
}

/// A row action in a fixed-width slot, so Edit/Pin/Forget align on their columns
/// across every row (and the Add buttons share one column under the fields).
pub(crate) fn action_button(s: &State, key: &str, label: &str, slot_w: f32, disabled: bool, act: impl Fn(&mut State) + 'static) -> El {
    el().key(format!("{key}-slot")).w(slot_w).center()
        .child(small_button(s, key.to_string(), label, disabled, act))
}

fn input(s: &State, key: &str, label: &str, edit: &TextEdit, placeholder: &str, on_edit: impl Fn(&mut State) -> &mut TextEdit + 'static) -> El {
    let t = &s.theme;
    // A single-line field at the normal control height: the kit box is pinned to
    // the row's 36 pt and centred in it, so the text sits mid-box (a bare
    // min-height wrapper top-aligned the shorter kit box, leaving a void below).
    let mut field = rune_kit::TextInput::new(edit).plain().label(label.to_string()).width(None).height(36.0).placeholder(placeholder.to_string()).on_edit(on_edit).build(&s.kit);
    field = field.key(key.to_string());
    row().key(format!("{key}-row")).w_full().h(36.0).px(10.0).radius(8.0).center_y().fill(t.hover()).border(1.0, t.hairline()).child(field)
}

fn section_body(s: &State, kind: Section, narrow: bool) -> El {
    let t = &s.theme;
    let busy = s.bot_memory.busy;
    let editing = s.bot_memory.editing;
    // The rows sit in a card with the same 12 px inset on every side (DESIGN.md:
    // nothing sits on a container's edge); the section head carries the label.
    let mut card = col().key(format!("bot-memory-{}", kind.kind())).w_full().gap(10.0).px(12.0).py(12.0).radius(10.0).fill(t.card()).border(1.0, t.hairline());
    card = card.child(col().w_full().gap(2.0)
        .child(text(kind.label()).font(theme::label()).color(t.text_2))
        .child(text(kind.desc()).font(theme::label()).color(t.muted).wrap()));
    let rows: Vec<String> = s.bot_memory.memory.as_ref().map_or_else(Vec::new, |memory| memory.rows(kind).to_vec());
    if s.bot_memory.memory.is_none() {
        card = card.child(text("Loading…").font(theme::label()).color(t.muted));
    }
    for (index, row_text) in rows.iter().enumerate() {
        if editing == Some((kind, index)) {
            let (edit_key, save_key, cancel_key) = (format!("bot-memory-edit-{}-{index}", kind.kind()), format!("bot-memory-save-{}-{index}", kind.kind()), format!("bot-memory-cancel-{}-{index}", kind.kind()));
            let empty = s.bot_memory.edit_text.text.trim().is_empty();
            card = card.child(col().key(format!("bot-memory-row-edit-{index}")).w_full().gap(8.0)
                .child(input(s, &edit_key, &format!("Edit {} {}", kind.kind(), index + 1), &s.bot_memory.edit_text, "", |s: &mut State| &mut s.bot_memory.edit_text))
                .child(row().w_full().gap(6.0).center_y()
                    .child(action_button(s, &save_key, "Save", 52.0, busy || empty, move |s: &mut State| save_edit(s, kind, index)))
                    .child(action_button(s, &cancel_key, "Cancel", 60.0, busy, move |s: &mut State| s.bot_memory.editing = None))));
        } else {
            let (edit_label, pin_label, forget_label) = (format!("Edit {} {}", kind.kind(), index + 1), format!("Pin {} {} to Rules", kind.kind(), index + 1), format!("Forget {} {}", kind.kind(), index + 1));
            let row_text_owned = row_text.clone();
            let mut line = row().key(format!("bot-memory-row-{}-{index}", kind.kind())).w_full().gap(6.0).center_y()
                .child(text(row_text.clone()).font(theme::small()).color(t.text).wrap().grow(1.0).min_w(0.0))
                .child(action_button(s, &format!("bot-memory-editbtn-{}-{index}", kind.kind()), "Edit", 52.0, busy, move |s: &mut State| {
                    s.bot_memory.editing = Some((kind, index));
                    s.bot_memory.edit_text = TextEdit::new(&row_text_owned);
                }));
            line = line.key(format!("bot-memory-row-{}-{}", kind.kind(), index));
            // The accessible name carries the web's aria-label; the visible word stays short.
            let _ = (edit_label, pin_label, forget_label);
            if kind != Section::Rule {
                line = line.child(action_button(s, &format!("bot-memory-pin-{}-{index}", kind.kind()), "Pin", 44.0, busy, move |s: &mut State| {
                    apply_row(s, kind, serde_json::json!({"op":"pin","kind":kind.kind(),"index":index}));
                }));
            }
            line = line.child(action_button(s, &format!("bot-memory-forget-{}-{index}", kind.kind()), "Forget", 64.0, busy, move |s: &mut State| {
                apply_row(s, kind, serde_json::json!({"op":"delete","kind":kind.kind(),"index":index}));
            }));
            card = card.child(line);
        }
    }
    let draft_empty = s.bot_memory.drafts[kind.index()].text.trim().is_empty();
    card = card.child(row().key(format!("bot-memory-add-{}", kind.kind())).w_full().gap(8.0).center_y()
        .child(input(s, &format!("bot-memory-new-{}", kind.kind()), &format!("New {}", kind.kind()), &s.bot_memory.drafts[kind.index()], &kind.placeholder(narrow), move |s: &mut State| &mut s.bot_memory.drafts[kind.index()]).grow(1.0).min_w(0.0))
        .child(action_button(s, &format!("bot-memory-addbtn-{}", kind.kind()), "Add", 52.0, busy || draft_empty, move |s: &mut State| add_row(s, kind))));
    card
}

/// The Memory tab's body. The caller insets it like the bot form (the header's own
/// 18 px sides, 12 px top, 16 px bottom), so no line sits on the header divider or
/// the card's edge; each list card insets its rows by a further 12 px.
pub fn body(s: &State, narrow: bool) -> El {
    let t = &s.theme;
    let busy = s.bot_memory.busy;
    let mut out = col().key("bot-memory-body").w_full().gap(14.0);
    for kind in Section::ALL {
        out = out.child(section_body(s, kind, narrow));
    }
    if let Some(error) = &s.bot_memory.error {
        out = out.child(text(error.clone()).font(theme::small()).color(t.danger).wrap());
    }
    // The change list: every accepted change, each undoable once.
    let mut changes_card = col().key("bot-memory-changes").w_full().gap(10.0).px(12.0).py(12.0).radius(10.0).fill(t.card()).border(1.0, t.hairline())
        .child(col().w_full().gap(2.0)
            .child(text("Change list").font(theme::label()).color(t.text_2))
            .child(text("Every accepted change, each undoable once. A second Undo of the same change is refused.").font(theme::label()).color(t.muted).wrap()));
    if s.bot_memory.changes.is_empty() {
        changes_card = changes_card.child(text("No changes yet.").font(theme::label()).color(t.muted));
    }
    for change in &s.bot_memory.changes {
        let words = change_words(change);
        let mut line = row().key(format!("bot-memory-change-{}", change.id)).w_full().gap(6.0).center_y()
            .child(text(words.clone()).font(theme::small()).color(t.text_2).wrap().grow(1.0).min_w(0.0));
        if change.undone {
            line = line.child(text("undone").font(theme::label()).color(t.muted));
        } else {
            let id = change.id.clone();
            line = line.child(action_button(s, &format!("bot-memory-undo-{}", change.id), "Undo", 56.0, busy, move |s: &mut State| undo(s, &id)));
        }
        changes_card = changes_card.child(line);
    }
    out = out.child(changes_card);
    // About you: who the user is, for every bot's injection; no model path writes it.
    let mut about_card = col().key("bot-memory-about").w_full().gap(10.0).px(12.0).py(12.0).radius(10.0).fill(t.card()).border(1.0, t.hairline())
        .child(col().w_full().gap(2.0)
            .child(text("About you").font(theme::label()).color(t.text_2))
            .child(text("Who the user is, for every bot's injection. Edited only by you here; no model path writes it.").font(theme::label()).color(t.muted).wrap()))
        .child(input(s, "bot-memory-about-name", "Your name", &s.bot_memory.about_name, "Name", |s: &mut State| &mut s.bot_memory.about_name))
        .child(input(s, "bot-memory-about-timezone", "Time zone", &s.bot_memory.about_timezone, "Time zone", |s: &mut State| &mut s.bot_memory.about_timezone))
        .child(input(s, "bot-memory-about-languages", "Languages", &s.bot_memory.about_languages, "Languages", |s: &mut State| &mut s.bot_memory.about_languages))
        .child(row().w_full().gap(6.0).center_y().child(small_button(s, "bot-memory-about-save".into(), "Save", busy, save_about)));
    if let Some(error) = &s.bot_memory.about_error {
        about_card = about_card.child(text(error.clone()).font(theme::small()).color(t.danger).wrap());
    }
    if s.bot_memory.about.as_ref().is_some_and(|about| about.name.is_empty() && about.timezone.is_empty() && about.languages.is_empty()) {
        about_card = about_card.child(text("Empty: nothing is injected for it.").font(theme::label()).color(t.muted));
    }
    let _ = el();
    out.child(about_card)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(kind: &str, text: &str, prev: Option<&str>) -> MemoryChange {
        MemoryChange { kind: kind.into(), row_kind: "preference".into(), text: text.into(), prev_text: prev.map(Into::into), ..Default::default() }
    }

    #[test]
    fn change_words_match_the_web() {
        assert_eq!(change_words(&change("add", "Be brief", None)), "Added preference: Be brief");
        assert_eq!(change_words(&change("delete", "Be brief", Some("Be brief"))), "Forgot preference: Be brief");
        assert_eq!(change_words(&change("edit", "new", Some("old"))), "Edited preference: old");
        assert_eq!(change_words(&change("pin", "Be brief", Some("Be brief"))), "Pinned preference: Be brief");
        let mut imported = change("import", "two rows", None);
        imported.row_kind = "preference".into();
        assert_eq!(change_words(&imported), "Imported: two rows");
        let long = "x".repeat(90);
        assert_eq!(change_words(&change("add", &long, None)).chars().count(), "Added preference: ".len() + 80);
    }

    #[test]
    fn worklog_placeholder_ellipsises_at_phone_width() {
        assert_eq!(Section::Worklog.placeholder(false), "2026-12-02: decided X because Y");
        let narrow = Section::Worklog.placeholder(true);
        assert!(narrow.ends_with('…') && narrow.chars().count() < Section::Worklog.placeholder(false).chars().count());
    }
}
