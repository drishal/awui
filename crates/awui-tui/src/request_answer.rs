//! Typed answers and the optional denial note are one request's temporary state, not the composer.
//! A secret never reads its prefill and is drawn as a whole mask on every render. A native form's
//! named fields own UTF-8 carets through `Draft`; each edit is committed to its `FormControl` before
//! shared `native_form_data` reads it, so editing or selecting cannot move text to another control.
use crate::app::{App, PaneKey, WorkView};
use crate::config::Draft;
use crate::text::span;
use crate::theme::Role;
use awui_view::interaction_form::{native_form_data, parse_native_form, FormControl, NativeForm};
use awui_view::model::{Request, RequestKind};
use awui_view::session::Answer;
use serde_json::Value;

pub struct State {
    pub request_id: String,
    pub kind: RequestKind,
    denial: bool,
    pub title: String,
    pub subject: String,
    placeholder: String,
    pub text: Draft,
    pub form: NativeForm,
    fields: Vec<(usize, Draft)>,
    secret_fields: Vec<usize>,
    pub selected: usize,
    /// The selected checkbox or radio inside the current group, never a text cursor.
    pub cursor: usize,
}

impl State {
    /// Open only an input, editor, or parseable native form with supported controls.
    pub fn open(request: &Request) -> Option<Self> {
        if !matches!(
            request.kind,
            RequestKind::Text { .. } | RequestKind::Editor | RequestKind::Form
        ) {
            return None;
        }
        let form = if matches!(request.kind, RequestKind::Form) {
            let details: Value = serde_json::from_str(&request.detail).ok()?;
            let form = parse_native_form(details.get("html")?.as_str()?);
            if form.controls.is_empty() {
                return None;
            }
            form
        } else {
            NativeForm::default()
        };
        let secrets = if matches!(request.kind, RequestKind::Form) {
            let details: Value = serde_json::from_str(&request.detail).ok()?;
            password_fields(details.get("html")?.as_str()?, &form)
        } else {
            Vec::new()
        };
        let fields = form
            .controls
            .iter()
            .enumerate()
            .filter_map(|(at, control)| match control {
                FormControl::Field { value, .. } if !secrets.contains(&at) => Some((
                    at,
                    Draft {
                        text: value.clone(),
                        cursor: value.len(),
                    },
                )),
                FormControl::Field { .. } => Some((at, Draft::default())),
                _ => None,
            })
            .collect();
        let prefill = if matches!(request.kind, RequestKind::Text { secret: true }) {
            ""
        } else {
            request.prefill.as_str()
        };
        let mut state = Self {
            request_id: request.id.clone(),
            kind: request.kind.clone(),
            denial: false,
            title: request.title.clone(),
            subject: request.subject.clone(),
            placeholder: request.placeholder.clone(),
            text: Draft {
                text: prefill.to_owned(),
                cursor: 0,
            },
            form,
            fields,
            secret_fields: secrets,
            selected: 0,
            cursor: 0,
        };
        state.reset_option();
        Some(state)
    }

    /// Only approvals and choice questions have the actual Deny decision; typed answers cannot
    /// accidentally travel through the transport's fallback `Select("Deny")` branch.
    pub fn denying(request: &Request) -> Self {
        let denial = true;
        Self {
            request_id: request.id.clone(),
            kind: request.kind.clone(),
            denial,
            title: if denial {
                format!("Deny: {}", request.title)
            } else {
                request.title.clone()
            },
            subject: request.subject.clone(),
            placeholder: request.placeholder.clone(),
            text: Draft::default(),
            form: NativeForm::default(),
            fields: Vec::new(),
            secret_fields: Vec::new(),
            selected: 0,
            cursor: 0,
        }
    }

    fn secret(&self) -> bool {
        matches!(self.kind, RequestKind::Text { secret: true })
    }
    fn form_state(&self) -> bool {
        !self.denial && matches!(self.kind, RequestKind::Form)
    }
    fn editing_control(&self) -> bool {
        self.form_state() && self.selected < self.form.controls.len()
    }

    fn field_draft(&self) -> Option<&Draft> {
        if !self.form_state() {
            return Some(&self.text);
        }
        self.fields
            .iter()
            .find(|(at, _)| *at == self.selected)
            .map(|(_, draft)| draft)
    }
    fn field_draft_mut(&mut self) -> Option<&mut Draft> {
        if !self.form_state() {
            return Some(&mut self.text);
        }
        self.fields
            .iter_mut()
            .find(|(at, _)| *at == self.selected)
            .map(|(_, draft)| draft)
    }
    fn field_value(&self) -> Option<String> {
        self.field_draft().map(|draft| draft.text.clone())
    }

    fn commit_field(&mut self) {
        let Some(value) = self.field_value() else {
            return;
        };
        if let Some(FormControl::Field { value: current, .. }) =
            self.form.controls.get_mut(self.selected)
        {
            *current = value;
        }
    }
    fn char(&mut self, ch: char) {
        if let Some(draft) = self.field_draft_mut() {
            draft.insert(ch);
        }
        self.commit_field();
    }
    fn backspace(&mut self) {
        if let Some(draft) = self.field_draft_mut() {
            draft.backspace();
        }
        self.commit_field();
    }
    fn delete(&mut self) {
        if let Some(draft) = self.field_draft_mut() {
            draft.delete();
        }
        self.commit_field();
    }

    fn reset_option(&mut self) {
        self.cursor = match self.form.controls.get(self.selected) {
            Some(FormControl::Group { options, .. }) => options
                .iter()
                .position(|option| option.checked)
                .unwrap_or(0)
                .min(options.len().saturating_sub(1)),
            _ => 0,
        };
    }
    fn move_control(&mut self, delta: i32) {
        if !self.editing_control() {
            return;
        }
        self.selected =
            (self.selected as i32 + delta).clamp(0, self.form.controls.len() as i32) as usize;
        self.reset_option();
    }
    fn home_end(&mut self, delta: i32) {
        if let Some(draft) = self.field_draft_mut() {
            draft.cursor = if delta < 0 { 0 } else { draft.text.len() };
        } else if self.editing_control() {
            self.move_control(if delta < 0 { i32::MIN } else { i32::MAX });
        }
    }

    fn choose(&mut self, delta: i32) {
        if matches!(
            self.form.controls.get(self.selected),
            Some(FormControl::Field { .. })
        ) {
            if let Some(draft) = self.field_draft_mut() {
                if delta < 0 {
                    draft.left()
                } else {
                    draft.right()
                }
            }
        } else if !self.editing_control() && !self.form_state() {
            if let Some(draft) = self.field_draft_mut() {
                if delta < 0 {
                    draft.left()
                } else {
                    draft.right()
                }
            }
        }
        let Some(control) = self.form.controls.get_mut(self.selected) else {
            return;
        };
        match control {
            FormControl::Group {
                options,
                checked,
                radio,
                ..
            } => {
                if options.is_empty() {
                    checked.clear();
                    self.cursor = 0;
                    return;
                }
                self.cursor = (self.cursor.min(options.len() - 1) as i32 + delta)
                    .rem_euclid(options.len() as i32) as usize;
                if *radio {
                    for (at, option) in options.iter_mut().enumerate() {
                        option.checked = at == self.cursor;
                    }
                    update_checked(options, checked);
                }
            }
            FormControl::Select {
                options, selected, ..
            } => {
                if options.is_empty() {
                    selected.clear();
                    return;
                }
                let at = options
                    .iter()
                    .position(|option| option == selected)
                    .unwrap_or(0);
                *selected =
                    options[(at as i32 + delta).rem_euclid(options.len() as i32) as usize].clone();
            }
            FormControl::Field { .. } => {}
        }
    }

    fn space(&mut self) {
        if let Some(FormControl::Group {
            options,
            checked,
            radio,
            ..
        }) = self.form.controls.get_mut(self.selected)
        {
            if self.cursor >= options.len() {
                checked.clear();
                return;
            }
            if *radio {
                for (at, option) in options.iter_mut().enumerate() {
                    option.checked = at == self.cursor;
                }
            } else {
                options[self.cursor].checked = !options[self.cursor].checked;
            }
            update_checked(options, checked);
        } else {
            self.char(' ');
        }
    }

    fn answer(&mut self, app: &mut App) -> Option<Answer> {
        if !self.denial && matches!(self.kind, RequestKind::Approval | RequestKind::Question { .. }) {
            app.notice = "This request cannot be denied here".into();
            return None;
        }
        if self.denial {
            return Some(Answer::DenyWithReason(self.text.text.clone()));
        }
        match self.kind {
            RequestKind::Text { .. } | RequestKind::Editor => {
                if self.text.text.trim().is_empty() {
                    app.notice = "Type an answer first".into();
                    return None;
                }
                Some(if matches!(self.kind, RequestKind::Editor) {
                    Answer::Editor(self.text.text.clone())
                } else {
                    Answer::Input(self.text.text.clone())
                })
            }
            RequestKind::Form => {
                let mut data = native_form_data(&self.form);
                for control in &self.form.controls {
                    let FormControl::Field {
                        label,
                        name,
                        number,
                        value,
                        min,
                        max,
                        ..
                    } = control
                    else {
                        continue;
                    };
                    if value.trim().is_empty() {
                        data.insert(name.clone(), Value::String(value.clone()));
                        continue;
                    }
                    if !*number {
                        continue;
                    }
                    let Ok(number) = value.trim().parse::<f64>() else {
                        app.notice = format!("{label} must be a finite number");
                        return None;
                    };
                    if !number.is_finite() {
                        app.notice = format!("{label} must be a finite number");
                        return None;
                    }
                    if min.is_some_and(|min| number < min) || max.is_some_and(|max| number > max) {
                        let bounds = match (min, max) {
                            (Some(min), Some(max)) => format!("{min} to {max}"),
                            (Some(min), None) => format!("at least {min}"),
                            (None, Some(max)) => format!("at most {max}"),
                            (None, None) => String::new(),
                        };
                        app.notice = format!("{label} is outside its allowed range ({bounds})");
                        return None;
                    }
                    data.insert(name.clone(), Value::from(number));
                }
                Some(Answer::Form(data))
            }
            RequestKind::Approval | RequestKind::Question { .. } => None,
        }
    }
}

/// Native FormControl::Field intentionally describes semantic text/number fields, not secrecy.
/// Read password declarations once here, bounded by the number of parsed fields, to discard any
/// prefilled password and choose a full mask for that field on each draw. Labels can never mark one.
fn password_fields(html: &str, form: &NativeForm) -> Vec<usize> {
    let mut rest = html;
    let mut passwords = Vec::new();
    while let Some(start) = rest.find("<input") {
        rest = &rest[start + 6..];
        let Some(end) = rest.find('>') else { break };
        let (tag, after) = rest.split_at(end);
        rest = after;
        if !tag.split_ascii_whitespace().any(|part| {
            part.to_ascii_lowercase()
                .strip_prefix("type=")
                .is_some_and(|kind| kind.trim_matches(['\'', '"']) == "password")
        }) {
            continue;
        }
        let Some(name_part) = tag.split_once("name=") else {
            continue;
        };
        let name = name_part.1.trim_start();
        let name = name
            .strip_prefix('\'')
            .and_then(|value| value.split_once('\''))
            .map(|(name, _)| name)
            .or_else(|| {
                name.strip_prefix('"')
                    .and_then(|value| value.split_once('"'))
                    .map(|(name, _)| name)
            })
            .unwrap_or_else(|| name.split_ascii_whitespace().next().unwrap_or_default());
        if let Some((at, _)) = form
            .controls
            .iter()
            .enumerate()
            .find(|(_, control)| match control {
                FormControl::Field {
                    name: candidate, ..
                } => candidate == name,
                _ => false,
            })
        {
            passwords.push(at);
            if passwords.len() >= 500 {
                break;
            }
        }
    }
    passwords
}

fn update_checked(
    options: &mut [awui_view::interaction_form::FormOption],
    checked: &mut Vec<String>,
) {
    checked.clear();
    checked.extend(
        options
            .iter()
            .filter(|option| option.checked)
            .map(|option| option.value.clone()),
    );
}

/// Submit is accepted by the real session, not timed as an SSE settlement. The caller retains the
/// state on a validation or transport error. No denial reason is attached to a form or typed answer.
pub fn handle(mut state: State, app: &mut App, key: PaneKey) -> Option<State> {
    if state.denial
        && !matches!(
            state.kind,
            RequestKind::Approval | RequestKind::Question { .. }
        )
        || !state.denial
            && matches!(
                state.kind,
                RequestKind::Approval | RequestKind::Question { .. }
            )
    {
        app.notice = "This request cannot be denied here".into();
        return (!matches!(key, PaneKey::Close)).then_some(state);
    }
    match key {
        // A row is numbered by its control, a thousand apart, then by its option.
        PaneKey::Pick(at) => { state.selected = at / 1_000; state.cursor = at % 1_000; Some(state) }
        PaneKey::Close | PaneKey::Character('q')
            if state.editing_control() && state.selected == state.form.controls.len() =>
        {
            return None
        }
        PaneKey::Close => return None,
        PaneKey::Activate => {
            // Shift+Enter reaches the identical event as a newline in lib's PaneKey protocol;
            // handle emits a newline only on that explicit Character channel, never on Activate.
            let Some(answer) = state.answer(app) else {
                return Some(state);
            };
            let Some(session) = &app.session else {
                app.notice = "This chat has closed".into();
                return Some(state);
            };
            match session.answer(&state.request_id, answer) {
                Ok(()) => None,
                Err(error) => {
                    app.notice = format!("Could not answer: {error}");
                    Some(state)
                }
            }
        }
        PaneKey::Newline => {
            if matches!(state.kind, RequestKind::Editor) && !state.denial { state.text.insert('\n'); }
            Some(state)
        }
        PaneKey::Character(ch) => {
            state.char(ch);
            Some(state)
        }
        PaneKey::Space => {
            state.space();
            Some(state)
        }
        PaneKey::Backspace => {
            state.backspace();
            Some(state)
        }
        PaneKey::Delete => {
            state.delete();
            Some(state)
        }
        PaneKey::Move(delta) => {
            state.move_control(delta);
            Some(state)
        }
        PaneKey::NextPage(delta) => {
            state.home_end(delta);
            Some(state)
        }
        PaneKey::Left => {
            state.choose(-1);
            Some(state)
        }
        PaneKey::Right => {
            state.choose(1);
            Some(state)
        }
        PaneKey::NextFile(_) => Some(state),
    }
}

pub fn view(state: &State) -> WorkView {
    let mut page = WorkView::new(state.title.clone());
    if !state.subject.is_empty() { page.say(&state.subject, Role::SurfaceMuted); page.blank(); }
    if !state.form_state() {
        // The mask covers the whole draft; no typed character of a secret ever reaches a row.
        page.input("", &state.text, if state.denial { "Reason for denial (optional)" } else { &state.placeholder }, state.secret().then_some('*'));
        page.keys = if matches!(state.kind, RequestKind::Editor) { "Enter submit   S-Enter new line   Esc cancel" } else { "Enter submit   Esc cancel" }.into();
        return page;
    }
    for intro in &state.form.intro { page.say(intro, Role::SurfaceMuted); }
    for (at, control) in state.form.controls.iter().enumerate() {
        let active = state.selected == at;
        match control {
            FormControl::Group { legend, radio, options, checked, .. } => {
                page.head(legend.as_deref().unwrap_or("Choose"));
                for (index, option) in options.iter().enumerate() {
                    let on = if *radio { option.checked } else { checked.contains(&option.value) };
                    if active && index == state.cursor { page.focus = Some(page.rows.len()); }
                    let mark = match (*radio, on) { (true, true) => "(•)", (true, false) => "( )", (false, true) => "[x]", (false, false) => "[ ]" };
                    page.push(vec![span(&format!("{mark} "), if on { Role::Accent } else { Role::Muted }), span(if option.label.is_empty() { &option.value } else { &option.label }, Role::Text)]).pick_at(at * 1_000 + index);
                }
            }
            FormControl::Field { label, placeholder, number, min, max, .. } => {
                let bounds = match (min, max) {
                    _ if !*number => String::new(),
                    (Some(min), Some(max)) => format!(" ({min}–{max})"), (Some(min), None) => format!(" (at least {min})"), (None, Some(max)) => format!(" (at most {max})"), (None, None) => String::new(),
                };
                page.blank();
                let empty = Draft::default();
                let draft = state.fields.iter().find(|(field, _)| *field == at).map_or(&empty, |(_, draft)| draft);
                if active { page.focus = Some(page.rows.len()); }
                page.input(&format!("{label}{bounds}: "), draft, placeholder, state.secret_fields.contains(&at).then_some('*'));
                if let Some(row) = page.rows.last_mut() { row.pick_at(at * 1_000); }
                if !active { page.caret = None; }
            }
            FormControl::Select { label, selected, .. } => {
                page.blank();
                if active { page.focus = Some(page.rows.len()); }
                page.push(vec![span(&format!("{label}: "), Role::Muted), span(&format!("‹ {} ›", if selected.is_empty() { "None" } else { selected }), Role::Text)]).pick_at(at * 1_000);
            }
        }
    }
    page.blank();
    if state.selected == state.form.controls.len() { page.focus = Some(page.rows.len()); page.caret = None; }
    page.push(vec![span("Submit", Role::Text)]).pick_at(state.form.controls.len() * 1_000);
    // A caret belongs to one field; a group or a choice that is selected after it has none.
    if page.caret.map(|(row, _)| row) != page.focus { page.caret = page.caret.filter(|(row, _)| page.focus.is_some_and(|focus| *row >= focus) && matches!(state.form.controls.get(state.selected), Some(FormControl::Field { .. }))); }
    page.keys("↑↓ move   ←→ choose   Space toggle   Enter submit   Esc cancel")
}

#[cfg(test)]
mod tests {
    use super::*;
    fn request(kind: RequestKind) -> Request {
        Request {
            id: "r1".into(),
            kind,
            title: "Question".into(),
            detail: String::new(),
            subject: "Subject".into(),
            waited: 0,
            details: Vec::new(),
            prefill: String::new(),
            placeholder: String::new(),
            expires_at: None,
        }
    }
    fn rendered(state: &State) -> String { view(state).text() }

    #[test]
    fn a_secret_discards_its_prefill_and_masks_every_redraw() {
        let mut request = request(RequestKind::Text { secret: true });
        request.prefill = "never-api-key-prefill".into();
        let mut state = State::open(&request).expect("secret input");
        assert!(state.text.text.is_empty());
        state.char('é');
        state.char('中');
        let text = rendered(&state);
        assert!(
            text.contains("**") && !text.contains("é中") && !text.contains("never-api-key-prefill"),
            "{text}"
        );
        state.backspace();
        state.char('x');
        assert!(!rendered(&state).contains('中'));
    }

    #[test]
    fn field_edit_keeps_utf8_caret_and_context_stable() {
        let mut request = request(RequestKind::Form);
        request.detail = serde_json::json!({"html":"<form><input name='notes' value='a'><select name='mode'><option>one</option><option>two</option></select></form>"}).to_string();
        let mut state = State::open(&request).expect("form");
        state.char('é');
        state.choose(-1);
        state.char('！');
        assert_eq!(state.field_value().as_deref(), Some("a！é"));
        assert_eq!(state.field_draft().map(|draft| draft.cursor), Some(4));
        state.backspace();
        assert_eq!(
            state
                .field_draft()
                .map(|draft| (draft.text.as_str(), draft.cursor)),
            Some(("aé", 1))
        );
        state.choose(1);
        state.char('中');
        state.backspace();
        assert_eq!(state.field_value().as_deref(), Some("aé"));
        state.move_control(1);
        state.choose(1);
        assert!(state.field_draft().is_none());
        assert_eq!(
            native_form_data(&state.form)["notes"],
            serde_json::json!("aé")
        );
        assert_eq!(
            native_form_data(&state.form)["mode"],
            serde_json::json!("two")
        );
    }
}
