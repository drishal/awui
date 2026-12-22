//! The chat's chain (`StatusStack.tsx`'s chain rows; `Composer.tsx`'s `addThen`): steps the
//! server runs once the run before them settles, even with this window closed — send a message,
//! or hand the chat off to another harness carrying one. The whole chain replaces at once
//! (`PUT /api/chats/:id/chain`), a paused chain resumes or clears from its row, and
//! Ctrl+Shift+Enter while a run goes appends this draft as the next send step.

use serde_json::Value;

use crate::State;

/// One chain step as the record carries it (the server adds the `id`).
#[derive(Debug, Clone, PartialEq)]
pub enum ChainStep {
    Send { id: String, text: String },
    Handoff { id: String, harness: String, prompt: Option<String> },
}

impl ChainStep {
    pub fn id(&self) -> &str {
        match self {
            Self::Send { id, .. } | Self::Handoff { id, .. } => id,
        }
    }
}

/// The chain as the open chat's record left it, in run order.
pub fn steps(s: &State) -> Vec<ChainStep> {
    let Some(array) = s.session.as_ref().and_then(|session| session.value.get("chain")).and_then(Value::as_array) else {
        return Vec::new();
    };
    array
        .iter()
        .filter_map(|step| {
            let id = step.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
            match step.get("kind").and_then(Value::as_str) {
                Some("send") => step.get("text").and_then(Value::as_str).map(|text| ChainStep::Send { id, text: text.to_string() }),
                Some("handoff") => step.get("harness").and_then(Value::as_str).map(|harness| ChainStep::Handoff {
                    id,
                    harness: harness.to_string(),
                    prompt: step.get("prompt").and_then(Value::as_str).filter(|prompt| !prompt.trim().is_empty()).map(str::to_string),
                }),
                _ => None,
            }
        })
        .collect()
}

/// Why the chain waits (`chainPaused`), while it does.
pub fn paused(s: &State) -> Option<String> {
    s.session
        .as_ref()
        .and_then(|session| session.value.get("chainPaused"))
        .and_then(Value::as_str)
        .filter(|reason| !reason.is_empty())
        .map(str::to_string)
}

/// The steps in the wire's plain form (the web's `setChain` mapping: no ids, a handoff prompt
/// only while it carries words).
pub fn plain(steps: &[ChainStep]) -> Vec<Value> {
    steps
        .iter()
        .map(|step| match step {
            ChainStep::Send { text, .. } => serde_json::json!({ "kind": "send", "text": text }),
            ChainStep::Handoff { harness, prompt, .. } => {
                let mut body = serde_json::json!({ "kind": "handoff", "harness": harness });
                if let Some(prompt) = prompt.as_ref().filter(|prompt| !prompt.trim().is_empty()) {
                    body["prompt"] = Value::String(prompt.clone());
                }
                body
            }
        })
        .collect()
}

/// Replace the whole chain; a refusal lands where the web's puts it, under the composer.
pub fn set_chain(s: &mut State, steps: &[ChainStep], resume: bool) -> bool {
    let Some(session) = &s.session else { return false };
    let (client, chat) = session.action_client();
    match client.replace_chain(&chat, &plain(steps), resume) {
        Ok(()) => true,
        Err(error) => {
            s.composer.error = Some(error.to_string());
            false
        }
    }
}

/// The draft as the chain's next step (Ctrl+Shift+Enter, and the Then button's job): sent once
/// the run before it is over. Only what went into the step leaves the composer.
pub fn add_then(s: &mut State) {
    let draft = s.draft.text.trim().to_string();
    if draft.is_empty() {
        return;
    }
    let mut next = steps(s);
    next.push(ChainStep::Send { id: String::new(), text: draft.clone() });
    if set_chain(s, &next, false) && s.draft.text.trim() == draft {
        s.draft = rune::TextEdit::new("");
        s.draft.focused = true;
    }
}

/// A queued hand-off takes the rest of the chain with it once the current run settles.
pub fn add_handoff(s: &mut State, harness: &str) {
    let draft = s.draft.text.trim().to_string();
    let mut next = steps(s);
    next.push(ChainStep::Handoff { id: String::new(), harness: harness.to_string(), prompt: (!draft.is_empty()).then_some(draft.clone()) });
    if set_chain(s, &next, false) && s.draft.text.trim() == draft {
        s.draft = rune::TextEdit::new("");
        s.draft.focused = true;
        s.composer.last_handoff = Some(harness.to_string());
    }
}

/// Remove one step from the chain, by its server id.
pub fn remove_step(s: &mut State, id: &str) {
    let next: Vec<ChainStep> = steps(s).into_iter().filter(|step| step.id() != id).collect();
    set_chain(s, &next, false);
}

/// Let a paused chain go on from its first step.
pub fn resume(s: &mut State) {
    let current = steps(s);
    set_chain(s, &current, true);
}

/// Drop the whole chain.
pub fn clear(s: &mut State) {
    set_chain(s, &[], false);
}

/// A harness id as its display name, or the id itself while the list has not loaded.
pub fn harness_name(s: &State, id: &str) -> String {
    s.harnesses.iter().find(|harness| harness.id == id).map_or_else(|| id.to_string(), |harness| harness.display_name.clone())
}

/// A step's words as the stack row shows them.
pub fn step_text(s: &State, step: &ChainStep) -> String {
    match step {
        ChainStep::Send { text, .. } => text.clone(),
        ChainStep::Handoff { harness, prompt, .. } => {
            let mut words = format!("Hand off to {}", harness_name(s, harness));
            if let Some(prompt) = prompt {
                words.push_str(&format!(": {prompt}"));
            }
            words
        }
    }
}

/// A still of the paused chain in the status stack, for the parity pictures.
pub fn scene(s: &mut State) {
    s.load_record(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/showcase.json")));
    s.session = Some(crate::session::Session::recorded("http://127.0.0.1:1", "chat-1", serde_json::json!({
        "chatId": "chat-1", "harnessId": "fake", "status": "running", "title": "live",
        "items": [], "pending": [], "capabilities": {}, "config": {},
        "chain": [
            {"id": "a", "kind": "send", "text": "Then summarise the tests"},
            {"id": "b", "kind": "handoff", "harness": "claude", "prompt": "Continue with the fix"}
        ],
        "chainPaused": "Stopped after the last run failed",
        "workspace": {"id": "ws", "path": "/workspace/demo", "name": "demo"}
    })));
    s.harnesses = vec![serde_json::from_value(serde_json::json!({
        "id": "claude", "displayName": "Claude Code", "available": true,
        "capabilities": {}, "accent": "#d97757"
    })).expect("a harness status")];
    // No apply_session: the fixture's turns stay drawn under the dock, as a live chat's would.
    s.working = true;
    s.draft = rune::TextEdit::new("and one more thing after that");
    s.draft.focused = true;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(id: &str) -> ChainStep {
        ChainStep::Send { id: id.into(), text: format!("step {id}") }
    }

    #[test]
    fn plain_steps_drop_ids_and_empty_prompts() {
        let steps = vec![
            step("a"),
            ChainStep::Handoff { id: "b".into(), harness: "claude".into(), prompt: Some("carry this".into()) },
            ChainStep::Handoff { id: "c".into(), harness: "pi".into(), prompt: None },
            ChainStep::Handoff { id: "d".into(), harness: "omp".into(), prompt: Some("  ".into()) },
        ];
        assert_eq!(
            plain(&steps),
            vec![
                serde_json::json!({"kind":"send","text":"step a"}),
                serde_json::json!({"kind":"handoff","harness":"claude","prompt":"carry this"}),
                serde_json::json!({"kind":"handoff","harness":"pi"}),
                serde_json::json!({"kind":"handoff","harness":"omp"}),
            ]
        );
    }

    #[test]
    fn steps_and_paused_read_the_record_leniently() {
        let mut s = State::new();
        s.prefs = crate::prefs::Prefs::memory();
        assert!(steps(&s).is_empty() && paused(&s).is_none(), "no chat, no chain");
        s.session = Some(crate::session::Session::recorded("http://127.0.0.1:1", "chat-1", serde_json::json!({
            "chatId": "chat-1", "harnessId": "fake", "status": "idle", "title": "live",
            "items": [], "pending": [], "capabilities": {}, "config": {},
            "chain": [
                {"id": "a", "kind": "send", "text": "next"},
                {"id": "b", "kind": "handoff", "harness": "claude"},
                {"kind": "mystery"},
                null
            ],
            "chainPaused": "Stopped",
            "workspace": {"id": "ws", "path": "/workspace/demo", "name": "demo"}
        })));
        let found = steps(&s);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0], ChainStep::Send { id: "a".into(), text: "next".into() });
        assert_eq!(harness_name(&s, "claude"), "claude", "an unloaded harness names by id");
        assert_eq!(paused(&s).as_deref(), Some("Stopped"));
    }

    // -- loopback proof: the rows draw from the record, and each action PUTs the whole chain

    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::mpsc;

    fn read_request(socket: &mut std::net::TcpStream) -> String {
        socket.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
        let mut input = Vec::new();
        let mut chunk = [0u8; 8192];
        let end = loop {
            let count = socket.read(&mut chunk).expect("request bytes");
            assert!(count > 0);
            input.extend_from_slice(&chunk[..count]);
            let Some(split) = input.windows(4).position(|window| window == b"\r\n\r\n").map(|at| at + 4) else { continue };
            let len = String::from_utf8_lossy(&input[..split])
                .lines()
                .find_map(|line| line.split_once(':').filter(|(name, _)| name.eq_ignore_ascii_case("content-length")).map(|(_, v)| v.trim().parse::<usize>().unwrap()))
                .unwrap_or(0);
            break split + len;
        };
        while input.len() < end {
            let count = socket.read(&mut chunk).unwrap();
            input.extend_from_slice(&chunk[..count]);
        }
        String::from_utf8(input[..end].to_vec()).unwrap()
    }

    fn serve_chain() -> (String, mpsc::Receiver<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let (tx, rx) = mpsc::channel::<String>();
        std::thread::spawn(move || {
            while let Ok((mut socket, _)) = listener.accept() {
                let body = read_request(&mut socket);
                if body.starts_with("PUT /api/chats/chat-1/chain") || body.starts_with("POST /api/chats/chat-1/messages") {
                    let _ = tx.send(body.clone());
                }
                let _ = socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}");
            }
        });
        (base, rx)
    }

    fn chain_state(base: &str) -> State {
        let mut s = State::new();
        s.prefs = crate::prefs::Prefs::memory();
        s.player.no_stream = true;
        s.session = Some(crate::session::Session::recorded(base, "chat-1", serde_json::json!({
            "chatId": "chat-1", "harnessId": "fake", "status": "running", "title": "live",
            "items": [], "pending": [], "capabilities": {}, "config": {},
            "chain": [
                {"id": "a", "kind": "send", "text": "Then summarise the tests"},
                {"id": "b", "kind": "handoff", "harness": "claude", "prompt": "Continue with the fix"}
            ],
            "chainPaused": "Stopped after the last run failed",
            "workspace": {"id": "ws", "path": "/workspace/demo", "name": "demo"}
        })));
        s.harnesses = vec![serde_json::from_value(serde_json::json!({
            "id": "claude", "displayName": "Claude Code", "available": true, "capabilities": {}, "accent": "#d97757"
        })).expect("a harness status"), serde_json::from_value(serde_json::json!({
            "id": "fake-b", "displayName": "Fake B", "available": true, "capabilities": {}, "accent": "#d97757"
        })).expect("a second harness status")];
        s.apply_session();
        s.working = true;
        s
    }

    fn put_body(rx: &mpsc::Receiver<String>) -> Value {
        let raw = rx.recv_timeout(std::time::Duration::from_secs(5)).expect("a chain PUT arrived");
        let split = raw.find("\r\n\r\n").expect("request head") + 4;
        serde_json::from_str(&raw[split..]).expect("a JSON body")
    }

    #[test]
    fn the_paused_chain_draws_its_steps_and_remove_puts_the_rest() {
        let (base, rx) = serve_chain();
        let mut s = chain_state(&base);
        s.island.open_at(awui_view::island::Section::Queue);
        s.draft = rune::TextEdit::new("later");
        s.draft.focused = true;
        let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
        rt.frame(0.0);
        let labels: Vec<String> = rt.elements().iter().filter_map(|e| e.label.clone()).collect();
        assert!(labels.iter().any(|l| l == "Paused: Stopped after the last run failed"), "paused row: {labels:?}");
        assert!(labels.iter().any(|l| l == "Resume") && labels.iter().any(|l| l == "Clear"), "resume and clear");
        assert!(labels.iter().any(|l| l == "Then summarise the tests"), "the send step");
        assert!(labels.iter().any(|l| l == "Hand off to Claude Code: Continue with the fix"), "the handoff step");
        assert!(labels.iter().any(|l| l == "Remove step 1 of the chain"), "remove marks");
        rt.click("chain-remove-a");
        rt.frame(0.0);
        assert_eq!(put_body(&rx), serde_json::json!({"steps":[{"kind":"handoff","harness":"claude","prompt":"Continue with the fix"}]}));
    }

    #[test]
    fn resume_puts_the_same_steps_with_the_flag_and_clear_puts_none() {
        let (base, rx) = serve_chain();
        let mut s = chain_state(&base);
        s.island.open_at(awui_view::island::Section::Queue);
        let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
        rt.frame(0.0);
        rt.click("chain-resume");
        rt.frame(0.0);
        assert_eq!(
            put_body(&rx),
            serde_json::json!({"steps":[{"kind":"send","text":"Then summarise the tests"},{"kind":"handoff","harness":"claude","prompt":"Continue with the fix"}],"resume":true})
        );
        rt.click("chain-clear");
        rt.frame(0.0);
        assert_eq!(put_body(&rx), serde_json::json!({"steps":[]}));
    }

    #[test]
    fn the_running_menu_chooses_a_chain_and_a_handoff() {
        let (base, rx) = serve_chain();
        let mut s = chain_state(&base);
        s.composer.send_menu = true;
        s.draft = rune::TextEdit::new("hand this message over once this run is finished");
        let rt = rune::Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(false, 1.0));
        let mut rt = crate::fold_give::stepped(rt);
        rt.frame(0.0);
        assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("running-send-menu")));
        assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("send-action-steer")));
        assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("send-action-stop-send")));
        rt.click("send-action-then");
        rt.frame(0.0);
        assert!(rt.state.composer.then_menu);
        for _ in 0..30 { rt.frame(1.0 / 60.0); }
        let panel = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("then-children")).expect("nested hand-off panel");
        assert_eq!(panel.radius, 8.0);
        assert!(panel.fill.a > 0.0 && panel.border_color.is_some_and(|c| c.a > 0.0), "children are nested in a bordered panel, not flattened rows");
        let parent = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("running-send-menu")).expect("outer menu");
        assert!(panel.rect[0] - parent.rect[0] >= 6.0, "panel honors the outer inset: {panel:?}");
        assert!(parent.rect[0] + parent.rect[2] - (panel.rect[0] + panel.rect[2]) >= 6.0, "panel keeps a right inset too");
        let body = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("then-children-body")).expect("animated hand-off body");
        assert!(parent.rect[1] + parent.rect[3] + 6.0 >= body.rect[1] + body.rect[3], "menu height includes the panel, so the anchored menu unfolds without a clipped child: {parent:?} {body:?}");
        let title = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("send-action-chain")).expect("after-run row");
        let note = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("after-run-note")).expect("after-run helper");
        assert_eq!(title.rect[0], note.rect[0], "sub-hint shares the after-run row’s label edge");
        assert_eq!(rt.elements().iter().filter(|e| e.key.as_deref() == Some("after-run-note")).count(), 1, "the after-run hint is drawn once, not above each choice");
        let stop = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("send-action-stop-send")).expect("stop row");
        assert!(stop.rect[1] >= body.rect[1] + body.rect[3], "Stop and send sits after Then's choices, as on the web: {stop:?} {body:?}");
        rt.key(rune::KeyEvent { key: rune::Key::Escape, mods: rune::Mods::default() });
        for _ in 0..40 { rt.frame(1.0 / 60.0); }
        assert!(!rt.state.composer.then_menu);
        assert!(rt.elements().iter().any(|e| e.key.as_deref() == Some("send-action-then")));
        assert!(rt.state.composer.send_menu, "closing only the nested hand-off leaves the caret menu open");
        rt.click("send-action-then");
        for _ in 0..30 { rt.frame(1.0 / 60.0); }
        rt.click("send-handoff-fake-b");
        rt.frame(0.0);
        let handoff = put_body(&rx);
        assert!(handoff["steps"].as_array().expect("steps").iter().any(|step| step["kind"] == "handoff" && step["harness"] == "fake-b"), "{handoff}");
        assert_eq!(rt.state.composer.last_handoff.as_deref(), Some("fake-b"));
    }

    #[test]
    fn stop_and_send_uses_the_servers_one_send_transition() {
        let (base, rx) = serve_chain();
        let mut s = chain_state(&base);
        s.composer.send_menu = true;
        s.draft = rune::TextEdit::new("stop here and take this");
        let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
        rt.frame(0.0);
        rt.click("send-action-stop-send");
        let body = rx.recv_timeout(std::time::Duration::from_secs(3)).expect("send message");
        assert!(body.ends_with(r#"{"text":"stop here and take this","mode":"stopAndSend"}"#), "{body}");
        assert!(rt.state.draft.text.is_empty());
    }

    #[test]
    fn ctrl_shift_enter_while_working_appends_the_draft_as_a_send_step() {
        let (base, rx) = serve_chain();
        let mut s = chain_state(&base);
        s.draft = rune::TextEdit::new("one more afterwards");
        s.draft.focused = true;
        s.draft.set_caret(s.draft.text.len());
        let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
        rt.frame(0.0);
        rt.key(rune::KeyEvent { key: rune::Key::Enter, mods: rune::Mods { ctrl: true, shift: true, ..Default::default() } });
        rt.frame(0.0);
        let body = put_body(&rx);
        assert_eq!(body["steps"][2], serde_json::json!({"kind":"send","text":"one more afterwards"}), "the draft rides as the next step: {body}");
        assert!(rt.state.draft.text.is_empty(), "what went into the step leaves the composer");
    }
}
