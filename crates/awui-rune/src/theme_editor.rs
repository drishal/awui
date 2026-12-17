//! Make or change a base16 scheme (`ThemeEditor.tsx`, ledger row 50): a name, dark or light, and the
//! sixteen colours, each by swatch or by hex, with a base24 scheme's extra brights beside them.
//! The preview is built with the server's own colour roles (`awui_view::theme_scheme::build_theme_vars`),
//! so it shows exactly what the saved theme will look like, including the roles the contrast check had
//! to raise, which the note under it names. Saving goes to the server, which checks the scheme again:
//! POST creates (New, Duplicate), PUT replaces (Edit). A typed hex becomes the colour only once it is a
//! whole hex, exactly as on the web; until then the field stands invalid and the colour, preview and
//! save body keep the last whole one.
use std::collections::BTreeMap;

use rune::{Color, El, TextEdit, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, TextInput};

use crate::theme::{self, Theme};
use crate::State;

/// What each slot is for, in base16's own terms (web `ROLE`), with base24's brights named after theirs.
const ROLE: [(&str, &str); 24] = [
    ("base00", "Background"), ("base01", "Panels"), ("base02", "Selection"), ("base03", "Comments, borders"),
    ("base04", "Secondary text"), ("base05", "Text"), ("base06", "Light text"), ("base07", "Brightest"),
    ("base08", "Red: errors"), ("base09", "Orange"), ("base0A", "Yellow: warnings"), ("base0B", "Green: success"),
    ("base0C", "Cyan: info"), ("base0D", "Blue: accent, links"), ("base0E", "Purple: thinking"), ("base0F", "Brown"),
    ("base10", "Bright background"), ("base11", "Bright panels"), ("base12", "Bright red: errors"), ("base13", "Bright orange"),
    ("base14", "Bright green: success"), ("base15", "Bright cyan: info"), ("base16", "Bright blue: accent, links"), ("base17", "Bright purple: thinking"),
];

/// Every role build_theme_vars can nudge, in words (web `WORDS`).
fn role_word(role: &str) -> &str {
    match role {
        "text-2" => "secondary text",
        "muted-text" => "muted text",
        "muted" => "comments",
        "control-border" => "control borders",
        "accent" => "the accent",
        "link" => "links",
        "text" => "text",
        "danger" => "red text",
        "warn" => "warning text",
        "ok" => "green text",
        "info" => "cyan text",
        "orange" => "orange text",
        "thinking" => "purple text",
        "rare" => "yellow text",
        "brown" => "brown text",
        other => other,
    }
}

/// `Intl.ListFormat` conjunction: "a", "a and b", "a, b, and c".
fn list_words(words: &[String]) -> String {
    match words {
        [] => String::new(),
        [one] => one.clone(),
        [first, second] => format!("{first} and {second}"),
        _ => format!("{}, and {}", words[..words.len() - 1].join(", "), words[words.len() - 1]),
    }
}

/// A new theme starts from base16's own Default Dark (web `STARTER`).
pub fn starter() -> awui_client::ThemeSchemeInput {
    let palette: BTreeMap<String, String> = awui_view::theme_scheme::BASE16_KEYS
        .iter()
        .zip(["181818", "282828", "383838", "585858", "b8b8b8", "d8d8d8", "e8e8e8", "f8f8f8", "ab4642", "dc9656", "f7ca88", "a1b56c", "86c1b9", "7cafc2", "ba8baf", "a16946"])
        .map(|(key, hex)| (key.to_string(), format!("#{hex}")))
        .collect();
    awui_client::ThemeSchemeInput { name: "My theme".into(), variant: awui_client::ThemePolarity::Dark, palette, fonts: Default::default() }
}

/// Create a new theme, or replace one library file by its id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Save {
    Create,
    Edit(String),
}

/// The editor's whole draft: the typed fields, the last whole-hex palette they have made, and the save.
pub struct Editor {
    pub title: String,
    pub save_as: Save,
    pub name: TextEdit,
    /// The variant pick: true is Dark, as the web's Segmented.
    pub dark: bool,
    /// The slots shown, in order: the sixteen, plus base24's brights when the scheme has them.
    pub keys: Vec<&'static str>,
    /// What each hex field shows while typed.
    pub hexes: Vec<TextEdit>,
    /// The colours the fields have made whole (`#rrggbb` lower case), plus any palette key not shown.
    pub palette: BTreeMap<String, String>,
    pub fonts: awui_client::ThemeFonts,
    pub busy: bool,
    pub error: Option<String>,
    pub rx: Option<std::sync::mpsc::Receiver<Result<LibAnswer, String>>>,
}

impl std::fmt::Debug for Editor {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Editor").field("title", &self.title).field("save_as", &self.save_as).field("dark", &self.dark).field("keys", &self.keys).field("busy", &self.busy).field("error", &self.error).finish_non_exhaustive()
    }
}

/// What a finished save answers: the made or edited entry's name, and the library read behind it.
pub enum LibAnswer {
    Created { name: String, list: awui_client::ThemeList },
    Edited { id: String, list: awui_client::ThemeList },
}

fn normalised(hex: &str) -> Option<String> {
    awui_view::theme_scheme::is_hex_color(hex.trim()).then(|| {
        let digits = hex.trim().strip_prefix('#').unwrap_or(hex.trim());
        format!("#{}", digits.to_lowercase())
    })
}

impl Editor {
    /// Open on `initial` (a library entry shaped for the wire): the fields show its colours, a slot it
    /// lacks shows black as the web's `?? "#000000"`, and a scheme carrying base24 brights shows all 24.
    fn open(title: String, save_as: Save, initial: &awui_client::ThemeSchemeInput) -> Editor {
        let bright = awui_view::theme_scheme::BASE24_KEYS.iter().any(|key| initial.palette.contains_key(*key));
        let mut keys: Vec<&'static str> = awui_view::theme_scheme::BASE16_KEYS.to_vec();
        if bright {
            keys.extend(awui_view::theme_scheme::BASE24_KEYS);
        }
        let mut palette: BTreeMap<String, String> = initial.palette.iter().filter_map(|(key, value)| normalised(value).map(|hex| (key.clone(), hex))).collect();
        let hexes = keys
            .iter()
            .map(|key| {
                let hex = palette.entry(key.to_string()).or_insert_with(|| "#000000".into()).clone();
                TextEdit::new(&hex)
            })
            .collect();
        let mut name = TextEdit::new(&initial.name);
        name.focused = true;
        Editor {
            title,
            save_as,
            name,
            dark: initial.variant == awui_client::ThemePolarity::Dark,
            keys,
            hexes,
            palette,
            fonts: initial.fonts.clone(),
            busy: false,
            error: None,
            rx: None,
        }
    }

    /// Whether slot `index`'s typed text is not a whole hex (the web's invalid field).
    pub fn invalid(&self, index: usize) -> bool {
        self.hexes.get(index).is_some_and(|edit| normalised(&edit.text).is_none())
    }

    /// The scheme as the preview and the save body read it: the trimmed name (or "Custom", as the web's),
    /// the variant, and the palette the whole hexes have made.
    pub fn scheme(&self) -> awui_client::ThemeSchemeInput {
        let name = self.name.text.trim();
        awui_client::ThemeSchemeInput {
            name: if name.is_empty() { "Custom".into() } else { name.into() },
            variant: if self.dark { awui_client::ThemePolarity::Dark } else { awui_client::ThemePolarity::Light },
            palette: self.palette.clone(),
            fonts: self.fonts.clone(),
        }
    }

    /// The shared scheme the preview's roles come from.
    fn view_scheme(&self) -> awui_view::theme_scheme::Scheme {
        let input = self.scheme();
        awui_view::theme_scheme::Scheme {
            name: input.name,
            polarity: if self.dark { awui_view::theme_scheme::Polarity::Dark } else { awui_view::theme_scheme::Polarity::Light },
            palette: input.palette.iter().map(|(key, value)| (key.clone(), serde_json::Value::String(value.clone()))).collect(),
            fonts: awui_view::theme_scheme::SchemeFonts { sans: self.fonts.sans.clone(), mono: self.fonts.mono.clone() },
        }
    }

    /// Ready to save: named and not already saving (the web's disabled Save).
    pub fn ready(&self) -> bool {
        !self.busy && !self.name.text.trim().is_empty()
    }
}

/// A library entry as the editor's starting scheme, under `name` (the web's `schemeOf`).
fn scheme_of(entry: &awui_client::ThemeEntry, name: String) -> awui_client::ThemeSchemeInput {
    awui_client::ThemeSchemeInput { name, variant: entry.polarity, palette: entry.palette.clone(), fonts: entry.fonts.clone() }
}

/// New theme: the starter scheme in a blank editor.
pub fn open_new(s: &mut State) {
    s.appearance.theme_editor = Some(Editor::open("New theme".into(), Save::Create, &starter()));
}

/// Duplicate: the editor prefilled with a copy, named "<name> copy", saved as a new theme.
pub fn open_duplicate(s: &mut State, entry: &awui_client::ThemeEntry) {
    let initial = scheme_of(entry, format!("{} copy", entry.name));
    s.appearance.theme_editor = Some(Editor::open(format!("Copy of {}", entry.name), Save::Create, &initial));
}

/// Edit: the editor on an editable library scheme, saved back under its id.
pub fn open_edit(s: &mut State, entry: &awui_client::ThemeEntry) {
    let initial = scheme_of(entry, entry.name.clone());
    let id = entry.id.clone().unwrap_or_default();
    s.appearance.theme_editor = Some(Editor::open(format!("Edit {}", entry.name), Save::Edit(id), &initial));
}

/// Close without saving; the library is untouched.
pub fn close(s: &mut State) {
    s.appearance.theme_editor = None;
}

/// One typed hex field changed: cap it at the web input's seven characters, and once it is a whole hex
/// it becomes the slot's colour (#rrggbb lower case), as `setColor` on the web does.
fn typed(s: &mut State, index: usize) {
    let Some(editor) = s.appearance.theme_editor.as_mut() else { return };
    if let Some(edit) = editor.hexes.get_mut(index) {
        let capped: String = edit.text.chars().take(7).collect();
        edit.text = capped;
    }
    let Some(hex) = editor.hexes.get(index).and_then(|edit| normalised(&edit.text)) else { return };
    if let Some(key) = editor.keys.get(index) {
        editor.palette.insert(key.to_string(), hex);
    }
}

/// Save: POST a created scheme, PUT an edited one, through the server that checks it again.
pub fn save(s: &mut State) {
    let Some(editor) = s.appearance.theme_editor.as_ref() else { return };
    if !editor.ready() {
        return;
    }
    let Some(client) = crate::metadata_client(s) else {
        if let Some(editor) = s.appearance.theme_editor.as_mut() {
            editor.error = Some("This window has no server, so the library cannot be changed.".into());
        }
        return;
    };
    let input = editor.scheme();
    let save_as = editor.save_as.clone();
    if let Some(editor) = s.appearance.theme_editor.as_mut() {
        editor.busy = true;
        editor.error = None;
    }
    let (tx, rx) = std::sync::mpsc::channel();
    if let Some(editor) = s.appearance.theme_editor.as_mut() {
        editor.rx = Some(rx);
    }
    std::thread::spawn(move || {
        let answer = (|| -> Result<LibAnswer, String> {
            match &save_as {
                Save::Create => {
                    let made = client.create_theme_scheme(&input, None).map_err(|error| error.to_string())?;
                    Ok(LibAnswer::Created { name: made.name, list: client.themes().map_err(|error| error.to_string())? })
                }
                Save::Edit(id) => {
                    let _edited = client.update_theme(id, &input).map_err(|error| error.to_string())?;
                    Ok(LibAnswer::Edited { id: id.clone(), list: client.themes().map_err(|error| error.to_string())? })
                }
            }
        })();
        let _ = tx.send(answer);
    });
}

/// The save worker's answer: a made theme toasts and closes, an edited one refreshes and, when it is the
/// theme in use, the committed look is read again (the web's `onChanged`); a refusal stays in the editor.
pub fn poll(s: &mut State, tx: &mut rune::Tx) -> bool {
    let Some(editor) = s.appearance.theme_editor.as_ref() else { return false };
    let Some(rx) = &editor.rx else { return false };
    match rx.try_recv() {
        Ok(Ok(LibAnswer::Created { name, list })) => {
            s.appearance.library = Some(list);
            s.appearance.theme_editor = None;
            s.appearance.theme_lib_removed = None;
            let now = s.now;
            s.toasts.push("theme-created", &format!("Made “{name}”."), crate::toasts::Kind::Plain, now);
            true
        }
        Ok(Ok(LibAnswer::Edited { id, list })) => {
            s.appearance.library = Some(list);
            s.appearance.theme_editor = None;
            if s.appearance.theme_scheme.as_deref() == Some(id.as_str()) {
                crate::read_current_theme(s);
            }
            true
        }
        Ok(Err(error)) => {
            if let Some(editor) = s.appearance.theme_editor.as_mut() {
                editor.busy = false;
                editor.rx = None;
                editor.error = Some(error);
            }
            true
        }
        Err(std::sync::mpsc::TryRecvError::Empty) => {
            tx.wake_after(std::time::Duration::from_millis(16));
            false
        }
        Err(std::sync::mpsc::TryRecvError::Disconnected) => {
            if let Some(editor) = s.appearance.theme_editor.as_mut() {
                editor.rx = None;
            }
            false
        }
    }
}

fn colour(scheme_vars: &serde_json::Map<String, serde_json::Value>, name: &str, fallback: Color) -> Color {
    scheme_vars.get(name).and_then(|value| value.as_str()).and_then(rune::color::hex).unwrap_or(fallback)
}

/// The preview (`theme-preview`), drawn from the vars `build_theme_vars` hands the saved theme,
/// on its own box only: a sidebar slice, a prompt, a text and a muted line, the status chips,
/// a link, and the composer slice with its send dot.
fn preview(_s: &State, editor: &Editor) -> El {
    let built = awui_view::theme_scheme::build_theme_vars(&editor.view_scheme());
    let base = if editor.dark { Theme::dark() } else { Theme::light() };
    let v = &built.vars;
    let (bg, surface, surface2, border) = (
        colour(v, "--bg", base.bg),
        colour(v, "--surface", base.surface),
        colour(v, "--surface-2", base.surface_2),
        colour(v, "--border", base.border),
    );
    let (text_c, text2, muted) = (
        colour(v, "--text", base.text),
        colour(v, "--text-2", base.text_2),
        colour(v, "--muted", base.muted),
    );
    let (accent, link) = (colour(v, "--accent", base.accent), colour(v, "--link", base.link));
    let side_row = |words: &str, on: bool| {
        row()
            .w_full()
            .px(6.0)
            .py(4.0)
            .radius(4.0)
            .fill(if on { surface2 } else { Color::TRANSPARENT })
            .child(text(words).font(theme::small()).color(if on { text_c } else { text2 }).truncate())
    };
    let chip = |words: &str, tone: Color| {
        el().px(6.0).py(1.0).radius(4.0).fill(surface).child(text(words).font(theme::meta()).color(tone))
    };
    let narrow = crate::ui::narrow();
    row()
        .key("theme-preview")
        .role("img")
        .label("Preview")
        .w_full()
        // A floor, not a fixed height: at phone width the main column's lines wrap taller
        // than the web's 170 px floor, and the box must grow rather than spill over the note.
        .min_h(if narrow { 170.0 } else { 230.0 })
        .radius(12.0)
        .fill(bg)
        .border(1.0, border)
        .child(
            col()
                .key("tp-side")
                .w(if narrow { 118.0 } else { 125.0 })
                .h_full()
                .px(10.0)
                .py(10.0)
                .gap(4.0)
                .fill(surface)
                .child(text("awui").font(theme::heading()).color(text_c).truncate())
                .child(el().h(4.0))
                .child(side_row("Fix the build", true))
                .child(side_row("Review the PR", false))
                .child(side_row("Release notes", false)),
        )
        .child(
            col()
                .key("tp-main")
                .grow(1.0)
                .min_w(0.0)
                .h_full()
                .px(10.0)
                .py(10.0)
                .gap(7.0)
                .child(
                    row().w_full().justify_end().child(
                        el().px(8.0).py(5.0).radius(10.0).fill(surface2).child(text("Why does the test fail?").font(theme::small()).color(text_c).truncate()),
                    ),
                )
                .child(text("The fixture still uses the old port.").font(theme::small()).color(text_c).wrap())
                .child(text("Read tests/app.test.ts · 12 lines").font(theme::meta()).color(muted).wrap())
                .child(
                    row().key("tp-chips").gap(4.0)
                        .child(chip("passed", colour(v, "--ok", base.ok)))
                        .child(chip("1 warning", colour(v, "--warn", base.warn)))
                        .child(chip("1 failed", colour(v, "--danger", base.danger))),
                )
                .child(text("tests/app.test.ts").font(theme::small()).color(link))
                .child(el().grow(1.0))
                .child(
                    row()
                        .key("tp-composer")
                        .w_full()
                        .px(9.0)
                        .py(6.0)
                        .radius(10.0)
                        .fill(surface)
                        .border(1.0, border)
                        .center_y()
                        .child(text("Ask anything").font(theme::small()).color(muted).truncate().grow(1.0).min_w(0.0))
                        .child(el().key("tp-send").size(18.0, 18.0).radius(9.0).fill(accent)),
                ),
        )
}

/// One colour slot (`theme-color`): its swatch, its key over its role, and its hex field.
fn colour_field(s: &State, editor: &Editor, index: usize) -> El {
    let t = &s.theme;
    let (key, role) = ROLE[index];
    let hex = editor.palette.get(key).map(String::as_str).unwrap_or("#000000");
    let swatch = rune::color::hex(hex).unwrap_or(Color::BLACK);
    row()
        .key(format!("theme-colour-{key}"))
        .w_full()
        .h(36.0)
        .gap(8.0)
        .center_y()
        .child(
            el()
                .key(format!("theme-swatch-{key}"))
                .role("img")
                .label(format!("{key} colour"))
                .size(28.0, 28.0)
                .radius(4.0)
                .border(1.0, t.hairline_strong())
                .fill(swatch),
        )
        .child(
            col()
                .key(format!("theme-colour-text-{key}"))
                .grow(1.0)
                .min_w(0.0)
                .gap(0.0)
                .child(text(key).font(theme::mono_small_plain()).color(t.text).truncate())
                .child(text(role).font(theme::meta()).color(t.muted).truncate()),
        )
        .child(
            TextInput::new(&editor.hexes[index])
                .label(format!("{key} hex"))
                .width(Some(84.0))
                .invalid(editor.invalid(index))
                .text_style(theme::mono_small_plain())
                .on_edit(move |s: &mut State| &mut s.appearance.theme_editor.as_mut().expect("the theme editor is open").hexes[index])
                .on_change(move |s: &mut State, _tx: &mut rune::Tx| typed(s, index))
                .build(&s.kit)
                .key(format!("theme-hex-{key}")),
        )
}

/// The side column: the preview, the contrast and polarity notes, a refusal, and Cancel / Save theme.
fn side(s: &State, editor: &Editor) -> El {
    let t = &s.theme;
    let mut out = col().key("theme-editor-side").w_full().min_w(0.0).gap(10.0).child(preview(s, editor));
    let built = awui_view::theme_scheme::build_theme_vars(&editor.view_scheme());
    if !built.adjusted.is_empty() {
        let words: Vec<String> = built.adjusted.iter().map(|role| role_word(role).to_string()).collect();
        out = out.child(text(format!("Contrast is raised for {}, so every text stays readable.", list_words(&words))).font(theme::small()).color(t.text_2).wrap());
    }
    let bg = editor.palette.get("base00").map(String::as_str).unwrap_or("#000000");
    if awui_view::theme_scheme::polarity_of(bg) != editor.view_scheme().polarity {
        let polarity = if editor.dark { "dark" } else { "light" };
        let reads = if editor.dark { "light" } else { "dark" };
        out = out.child(text(format!("The background reads as {reads}, but the variant says {polarity}: buttons and the page's light/dark details follow the variant.")).font(theme::small()).color(t.text_2).wrap());
    }
    if let Some(error) = &editor.error {
        out = out.child(text(error.clone()).key("theme-editor-error").role("alert").font(theme::small()).color(t.danger).wrap());
    }
    let mut save_button = Button::new(if editor.busy { "Saving…" } else { "Save theme" }).variant(ButtonVariant::Contrast).control_size(ControlSize::Small);
    if !editor.ready() {
        save_button = save_button.disabled(true);
    }
    out.child(
        row()
            .key("theme-editor-actions")
            .w_full()
            .gap(8.0)
            .child(el().grow(1.0))
            .child(Button::new("Cancel").variant(ButtonVariant::Ghost).control_size(ControlSize::Small).on_press(|s: &mut State| close(s)).build(&s.kit).key("theme-editor-cancel"))
            .child(save_button.on_press(|s: &mut State| save(s)).build(&s.kit).key("theme-editor-save")),
    )
}

/// The editor dialog over Settings (the web's portal to <body>): name and variant, the colour slots,
/// then the preview side; stacked preview-first at phone width, as the web's media query does.
pub fn dialog(s: &State, window: (f32, f32)) -> Option<El> {
    let editor = s.appearance.theme_editor.as_ref()?;
    let t = &s.theme;
    let narrow = crate::ui::narrow();

    let name_col = col()
        .key("theme-editor-name")
        .grow(1.0)
        .min_w(160.0)
        .gap(4.0)
        .child(text("Name").font(theme::small()).color(t.text_2))
        .child(
            TextInput::new(&editor.name)
                .label("Name")
                .width(None)
                .on_edit(|s: &mut State| &mut s.appearance.theme_editor.as_mut().expect("the theme editor is open").name)
                .on_change(|s: &mut State, _tx: &mut rune::Tx| {
                    if let Some(editor) = s.appearance.theme_editor.as_mut() {
                        let capped: String = editor.name.text.chars().take(60).collect();
                        editor.name.text = capped;
                    }
                })
                .build(&s.kit)
                .key("theme-editor-name-input"),
        );
    let variant = crate::settings_ui::segmented(t, "theme-editor-variant", &["Dark", "Light"], usize::from(!editor.dark), |s, i| {
        if let Some(editor) = s.appearance.theme_editor.as_mut() {
            editor.dark = i == 0;
        }
    });
    let head = row().key("theme-editor-head").w_full().gap(12.0).items_end().child(name_col).child(variant);

    // The colour slots in two columns at desktop width, one under the other on a phone (the web grid).
    let mut fields = col().key("theme-editor-fields").grow(1.0).min_w(0.0).gap(14.0).child(head);
    let starts: Vec<usize> = if narrow { (0..editor.keys.len()).collect() } else { (0..editor.keys.len()).step_by(2).collect() };
    let pairs: Vec<Vec<El>> = starts
        .iter()
        .map(|start| {
            let count = if narrow { 1 } else { 2.min(editor.keys.len() - start) };
            (*start..start + count).map(|index| colour_field(s, editor, index)).collect()
        })
        .collect();
    let mut colours = col().key("theme-colours").role("group").label("Colours").w_full().gap(4.0);
    for pair in pairs {
        let mut r = row().w_full().gap(14.0);
        for field in pair {
            r = r.child(el().grow(1.0).min_w(0.0).child(field));
        }
        colours = colours.child(r);
    }
    fields = fields.child(colours);

    let side_el = side(s, editor);
    let body = if narrow {
        col().key("theme-editor-body").w_full().px(20.0).py(16.0).gap(20.0).child(el().w_full().child(side_el)).child(fields)
    } else {
        row().key("theme-editor-body").w_full().px(20.0).py(16.0).gap(20.0).items_start().child(fields).child(el().w(330.0).min_w(0.0).child(side_el))
    };
    Some(crate::dialog::shell(s, "theme-editor", &editor.title.clone(), 860.0, window, close, body))
}

/// Scene: Settings' Appearance with the editor open on the starter scheme (New theme).
pub fn scene_editor(s: &mut State, light: bool) {
    crate::theme_menu::scene_library(s, light);
    open_new(s);
}
