//! V05 follow-up geometry proofs for the start/role/worktree/compare dialogs (`rune-parity.md`'s V05
//! follow-up): the boxed dialog inputs at the web `.input`'s 34 px box with a real hairline edge, the
//! compare dialog's textarea at the chat font, and the model picker's Current line at one 12 px size.
//! Each test asserts genuine rendered geometry or visible content against the web reference numbers
//! (`controls.css`, `worktrees.css`, `model-picker.css`), never a recorded screenshot.
//!
//! Disjoint from the in-module suites (`worktree_ui::runtime_tests`, `compare_ui::tests`): these run
//! whole dialogs against a real `Runtime` and read element rectangles, no sockets and no server.

#[cfg(test)]
mod dialog_field_geometry_tests {
    use crate::State;
    use awui_client::Workspace;

    fn runtime(s: State, size: (f32, f32)) -> rune::Runtime<State> {
        let mut rt = rune::Runtime::new(s, crate::view, size, rune::Env::new(true, 1.0));
        rt.poll = Some(crate::poll);
        rt
    }

    fn settle(rt: &mut rune::Runtime<State>, frames: usize) {
        for step in 0..frames { rt.frame(step as f64 / 60.0); }
    }

    fn workspace_state() -> State {
        let mut s = State::new();
        s.prefs = crate::prefs::Prefs::memory();
        s.folders.open = true;
        s.folders.listing = Some(crate::workspace_ui::fixture_browse(None));
        s
    }

    fn compare_state() -> State {
        let mut s = State::new();
        s.prefs = crate::prefs::Prefs::memory();
        crate::start_ui::scene(&mut s);
        s.open_compare();
        s
    }

    #[test]
    fn the_typed_path_input_boxes_at_the_web_input_height_with_a_visible_edge() {
        let mut rt = runtime(workspace_state(), (1280.0, 900.0));
        settle(&mut rt, 6);
        // controls.css `.input`: min-height 34 px. The rune-kit default (28) fell a control short.
        let field = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("workspace-path-input")).expect("typed path input is drawn");
        assert!((field.rect[3] - 34.0).abs() <= 1.0, "typed path input at the web .input's 34px: {:?}", field.rect);
        // The web draws a 1 px `--hairline-strong` border; the kit elevation shadow read as none at all.
        // The dialogs draw that edge themselves, outside the field's fill: the box's border colour.
        let box_edge = rt.elements().into_iter()
            .filter(|e| e.border_color == Some(rt.state.theme.hairline_strong()) && e.radius == 8.0)
            .find(|e| e.rect[1] <= field.rect[1] && e.rect[1] + e.rect[3] >= field.rect[1] + field.rect[3] && e.rect[2] >= field.rect[2])
            .expect("the typed path input's box carries the web's hairline edge");
        assert!(box_edge.rect[3] >= field.rect[3] - 1.0, "the box wraps the field's 34px fill: {:?}", box_edge.rect);
    }

    #[test]
    fn the_worktree_form_fields_box_at_34px_with_the_hairline_edge() {
        let mut s = State::new();
        s.prefs = crate::prefs::Prefs::memory();
        s.worktree.open = true;
        s.worktree.workspace = Some(Workspace { id: "ws".into(), name: "awui".into(), path: "/projects/awui".into(), direnv: None });
        let mut rt = runtime(s, (1280.0, 900.0));
        settle(&mut rt, 6);
        for key in ["worktree-name", "worktree-base", "worktree-pr"] {
            let field = rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("{key} is drawn"));
            assert!((field.rect[3] - 34.0).abs() <= 1.0, "{key} at the web .input's 34px: {:?}", field.rect);
            let box_edge = rt.elements().into_iter()
                .filter(|e| e.border_color == Some(rt.state.theme.hairline_strong()) && e.radius == 8.0)
                .find(|e| e.rect[1] <= field.rect[1] && e.rect[1] + e.rect[3] >= field.rect[1] + field.rect[3] && e.rect[2] >= field.rect[2])
                .unwrap_or_else(|| panic!("{key}'s box carries the web's hairline edge"));
            assert!(box_edge.rect[3] >= field.rect[3] - 1.0, "{key}'s box wraps the field's fill: {:?}", box_edge.rect);
        }
    }

    #[test]
    fn the_compare_fields_box_at_34px_and_the_prompt_at_the_chat_font() {
        let mut rt = runtime(compare_state(), (1280.0, 900.0));
        settle(&mut rt, 6);
        for key in ["compare-name", "compare-base"] {
            let field = rt.elements().into_iter().find(|e| e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("{key} is drawn"));
            assert!((field.rect[3] - 34.0).abs() <= 1.0, "{key} at the web .input's 34px: {:?}", field.rect);
        }
        // worktrees.css `.compare-prompt`: rows=7 of the 21.75px chat line over 6px of padding, at least
        // the .input's 34px — 7*21.75 + 12 = 164.25, within a point of the web's measured 166.3 box.
        let prompt = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("compare-prompt")).expect("prompt area is drawn");
        assert!(prompt.rect[3] >= 150.0, "the empty prompt grows past the kit's 138.5px to the chat font's rows: {:?}", prompt.rect);
        // The container carries no typography of its own; the inner editor does.
        let line = rt.elements().into_iter()
            .filter(|e| e.path.starts_with("kit-root").then_some(()).is_some() && e.path.contains("compare-prompt"))
            .find_map(|e| e.text_style.as_ref().map(|s| s.line_height).filter(|h| (*h - 21.75).abs() <= 0.6));
        assert!(line.is_some(), "the prompt sets the dialog textarea's 21.75px line: {line:?}");
    }

    #[test]
    fn the_model_current_line_names_the_model_after_a_quiet_word() {
        let mut s = State::new();
        s.prefs = crate::prefs::Prefs::memory();
        crate::start_ui::scene(&mut s);
        s.open_model_picker("");
        let mut rt = runtime(s, (1280.0, 900.0));
        settle(&mut rt, 6);
        let word = rt.elements().into_iter().find(|e| e.path.ends_with("model-current/#0")).expect("the Current word is drawn");
        let style = word.text_style.as_ref().expect("the Current word carries its style");
        assert!((style.size - 12.0).abs() <= 0.1 && (style.weight - 400.0).abs() <= 0.1, "the word is the web's quiet 12/400: {style:?}");
        let name = rt.elements().into_iter().find(|e| e.path.ends_with("model-current/#1")).expect("the model name is drawn");
        let name_style = name.text_style.as_ref().expect("the model name carries its style");
        assert!((name_style.size - 13.0).abs() <= 0.1 && (name_style.weight - 600.0).abs() <= 0.1, "the model is the web's 13/600 strong: {name_style:?}");
        assert_eq!(name.text.as_deref(), Some("DeepSeek V4.1 Flash"), "the Current line names the fixture's model");
    }
}
