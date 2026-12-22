//! Long-string scenes and geometry tests for text that belongs to a bounded surface.
//! Web `white-space: nowrap` maps to `truncate`; normal wrapped prose maps to `wrap_anywhere` where tokens can be unbroken.

use crate::State;

const LONG_LABEL: &str = "Long descriptive choice label supplied by a harness";
const LONG_SENTENCE: &str = "Reads and searches; asks before any command, and edits are refused";
const LONG_MODEL: &str = "provider/very-long-reasoning-model-with-cutting-edge-capabilities-and-safety-guardrails";
const LONG_PROVIDER: &str = "https://models.internal.example/very/deep/catalog/provider-with-many/matching-names";
const LONG_BRANCH: &str = "feature/compare-every-text-container-before-long-unbroken-tokens-cross-the-window";
const LONG_PATH: &str = "/very/long/path/to/a/project/whose/name/contains/an-unusually-long-final-folder-segment";
const LONG_SESSION: &str = "Investigate a long-running native session with a title that ellipsises at the sidebar edge";
const LONG_META: &str = "workspace-with-unusually-long-checksum-0123456789abcdef0123456789abcdef0123456789abcdef";

/// Seed an ordinary chat with permissions, roles and a long-model catalogue.
fn seed(s: &mut State) {
    crate::picker_ui::scene_model_chat(s);
    if let Some(session) = s.session.as_mut() {
        session.value["capabilities"] = serde_json::json!({"supportsPermissionMode": true, "supportsAgentSelection": true});
        session.value["config"]["permissionModes"] = serde_json::json!([
            {"id": "default", "label": "Read only", "description": LONG_SENTENCE},
            {"id": "auto", "label": "Auto", "description": "Edits files in the workspace and asks before commands or network access"},
            {"id": "full", "label": "Full access", "description": "Runs anything without asking, anywhere on this machine"},
            {"id": "long", "label": LONG_LABEL, "description": LONG_SENTENCE}
        ]);
        session.value["config"]["permissionMode"] = "auto".into();
        if let Some(model) = session.value["config"]["models"].as_array_mut().and_then(|models| models.first_mut()) {
            model["key"] = format!("provider/{LONG_MODEL}").into();
            model["id"] = LONG_MODEL.into();
            model["name"] = LONG_MODEL.into();
            model["providerName"] = LONG_PROVIDER.into();
        }
        s.apply_session();
    }
    s.turns.clear();
    s.chat_items.clear();
    s.source.clear();
    s.open.clear();
    s.close_pops();
    s.perm_open = true;
    s.tabs.clear();
    s.active_tab = 0;
    s.sidebar_pref = Some(true);
}

/// Open a bounded permission menu from the ordinary composer.
fn seed_perm(s: &mut State) {
    seed(s);
    s.perm_open = true;
}

/// Open a long-model picker with a long query and provider heading.
fn seed_model(s: &mut State) {
    seed(s);
    s.perm_open = false;
    s.open_model_picker(LONG_PROVIDER);
    if let Some(picker) = s.picker.as_mut() {
        picker.query_seen = LONG_PROVIDER.into();
    }
}

/// Put long recent paths into the start screen's folder menu.
fn seed_folder(s: &mut State) {
    crate::start_ui::scene(s);
    s.folders.recent = vec![LONG_PATH.into(), "/workspace/demo".into()];
    s.start.menu = Some("folder".into());
}

/// Give a few sidebar rows long titles, metadata and tooltip content.
fn seed_sessions(s: &mut State) {
    crate::scene_session_nav(s, "row-hover");
    let index = 1;
    let id = s.rows[index].id.clone();
    let session = s.sessions.sessions.iter_mut().find(|session| session.id == id).expect("hovered row session");
    session.title = LONG_SESSION.into();
    if let Some(status) = session.agent_status.as_mut() { status.comment = LONG_META.into(); }
    if let Some((_, preview)) = s.nav.previews.first_mut() {
        if let Some(preview) = preview.as_mut() {
            preview.prompt = Some(LONG_SESSION.into());
            preview.answer = Some(LONG_META.into());
            preview.model = Some(LONG_MODEL.into());
            preview.files = vec![LONG_PATH.into()];
        }
    }
    s.inbox = crate::inbox::inbox(&s.sessions, crate::wall_ms());
    s.rows = s.inbox.rows.clone();
    s.nav.hover = Some(index);
}

/// Seed the job card and Active work panel with extreme counts and metadata.
fn seed_job(s: &mut State) {
    let now = crate::wall_ms();
    let job = serde_json::json!({
        "id": LONG_META, "kind":"shell", "status":"running", "label": LONG_MODEL,
        "title": "A long job title and command that must surrender to its card's inset", "startedAt": now - 2000.0,
        "widget": {
            "title": "extreme metrics", "stage": LONG_META,
            "headline": {"text":"100000000000000000000", "label":"milliseconds elapsed in this test"},
            "blocks": [
                {"kind":"stat", "items":[{"label":"passed and checked checks", "text":"100000000000", "tone":"success"}, {"label":"failed tasks waiting on approval", "text":"100000000000", "tone":"error"}]},
                {"kind":"spark", "label":"many per microsecond measured during testing", "values":[2,5,9,12], "last":"100000000000000000000"},
                {"kind":"text", "text": LONG_META}
            ]
        }
    });
    let call = serde_json::json!({
        "kind":"tool", "id":"call-wait", "name":"bash", "category":"command", "args":"{}", "status":"done", "output":"", "truncated": false, "summary":"", "paths": [], "at": now - 3000.0, "jobs": [job]
    });
    let record = serde_json::json!({
        "chatId": "long-job", "harnessId": "fake", "status": "running", "title": "long job",
        "workspace": {"id":"ws","name":"demo","path":"/workspace/demo"},
        "items": [
            {"kind":"user", "id":"u1", "text":"Run the long job", "at": now - 4000.0},
            call,
            {"kind":"assistant", "id":"a1", "text":"The long job is running.", "at": now - 1000.0}
        ], "pending": [], "config": {}, "capabilities": {}
    });
    s.session = Some(crate::session::Session::recorded("http://127.0.0.1:9", "long-job", record));
    s.apply_session();
    s.ctx_open = true;
    s.open.insert("background".into());
    s.open.insert(format!("ctx-job-{LONG_META}"));
}

/// A race member's long branch crosses both its header and metadata row before constraints.
fn seed_race(s: &mut State) {
    crate::start_ui::scene(s);
    s.races.race = Some(crate::race_ui::sample());
    s.races.open = true;
    if let Some(member) = s.races.race.as_mut().and_then(|race| race.members.first_mut()) {
        member.branch = LONG_BRANCH.into();
        member.model = Some(LONG_MODEL.into());
        member.files = Some(vec![serde_json::from_value(serde_json::json!({"path": format!("{LONG_PATH}/diff.ts"), "added": 42, "removed": 11, "binary": false})).unwrap()]);
    }
}

#[cfg(test)]
/// Keep all visible text inside `container`, skipping clipped/scrolled children.
fn assert_text_within(rt: &rune::Runtime<State>, container: &str, pad: f32) {
    let root = key_rect(rt, container);
    let elements = rt.elements();
    let container_index = elements.iter().position(|element| element.key.as_deref() == Some(container)).expect("keyed container drawn");
    for (index, text) in elements.iter().enumerate().filter(|(_, element)| element.text.is_some() && !element.inert && !element.exiting) {
        if index < container_index || text.visible[2] <= 0.0 || text.visible[3] <= 0.0 { continue; }
        let mut parent = text.parent;
        let owned = loop {
            let Some(at) = parent else { break false };
            if at == container_index { break true; }
            if elements[at].scroll_axes[0] { break false; }
            parent = elements[at].parent;
        };
        if !owned { continue; }
        assert!(text.rect[0] + text.inset[0] >= root[0] + pad - 0.5, "{container}: {:?} starts past its inset: {:?}, card {:?}", text.text, text.rect, root);
        assert!(text.rect[0] + text.rect[2] - text.inset[2] <= root[0] + root[2] - pad + 0.5, "{container}: {:?} crosses the right inset: {:?}, card {:?}", text.text, text.rect, root);
    }
}

#[cfg(test)]
/// The keyed container, not a synthetic element nearby with a similar key.
fn key_rect(rt: &rune::Runtime<State>, key: &str) -> [f32; 4] {
    rt.elements().iter().find(|element| element.key.as_deref() == Some(key)).map(|element| element.rect).unwrap_or_else(|| panic!("{key} drawn"))
}

#[cfg(test)]
/// The text's parent links are more precise than a key repeated in two job cards.
fn assert_detail_job_inside(rt: &rune::Runtime<State>) {
    let elements = rt.elements();
    for (detail, root) in elements.iter().enumerate().filter(|(_, element)| element.key.as_deref() == Some("job-detail")).map(|(index, element)| (index, element.rect)).collect::<Vec<_>>() {
    for (index, text) in elements.iter().enumerate().filter(|(_, element)| element.text.is_some() && !element.inert && !element.exiting) {
        if index < detail || text.visible[2] <= 0.0 || text.visible[3] <= 0.0 { continue; }
        let Some(parent) = text.parent else { continue };
        if parent == detail {
            assert!(text.rect[0] >= root[0] - 0.5 && text.rect[0] + text.rect[2] <= root[0] + root[2] + 0.5, "direct card text {:?} leaves card: {text:?} vs {:?}", text.text, root);
            continue;
        }
        let ancestor = elements.get(parent).expect("text parent");
        assert!(text.rect[0] >= root[0] - 0.5 && text.rect[0] + text.rect[2] <= root[0] + root[2] + 0.5, "nested card text {:?} (parent {:?}) leaves card: {:?} vs {:?}", text.text, ancestor.text, text.rect, root);
    }
}
}

#[cfg(test)]
fn rt(s: State, size: (f32, f32)) -> rune::Runtime<State> {
    let mut rt = rune::Runtime::new(s, crate::view, size, rune::Env::new(true, 1.0));
    for _ in 0..8 { rt.frame(0.016); }
    rt
}

pub(crate) fn long_text_scene(s: &mut State, name: &str, light: bool) {
    match name {
        "perm-menu" => seed_perm(s),
        "model" => seed_model(s),
        "folder" => seed_folder(s),
        "sessions" => seed_sessions(s),
        "job" => seed_job(s),
        "race" => seed_race(s),
        _ => panic!("unknown long-text scene {name}"),
    }
    s.set_scheme(light);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permission_menu_wraps_descriptions_and_keeps_checks_inside_at_both_widths() {
        for width in [1280.0, 820.0] {
            let mut s = State::new();
            seed_perm(&mut s);
            assert!(s.perm_open, "fixture opens the actual permission picker");
            let rt = rt(s, (width, 1200.0));
            let elements = rt.elements();
            let menu = elements.iter().find(|e| e.key.as_deref() == Some("perm-menu")).unwrap();
            assert!(menu.rect[0] >= 0.0 && menu.rect[0] + menu.rect[2] <= width + 0.5, "menu fits at {width}: {:?}", menu.rect);
            assert_text_within(&rt, "perm-menu", 6.0);
            assert!(elements.iter().filter(|e| e.text.as_deref() == Some(LONG_SENTENCE)).all(|e| e.wrap), "long description wraps");
            assert!(elements.iter().any(|e| e.key.as_deref() == Some("perm-1") && e.rect[3] > 36.0), "the active description grows its row");
        }
    }

    #[test]
    fn model_picker_query_and_rows_stay_inside_at_both_widths() {
        for width in [1280.0, 820.0] {
            let mut s = State::new();
            seed_model(&mut s);
            let rt = rt(s, (width, 800.0));
            assert_text_within(&rt, "model-menu", 1.0);
        }
    }

    #[test]
    fn recent_folder_menu_truncates_long_paths_instead_of_widening() {
        let mut s = State::new();
        seed_folder(&mut s);
        let rt = rt(s, (820.0, 800.0));
        let elements = rt.elements();
        let path = elements.iter().find(|e| e.text.as_deref().is_some_and(|text| text.contains("final-folder"))).unwrap();
        assert!(path.truncate, "the web's one-line path ellipsises");
        assert_text_within(&rt, "start-folder-menu", 6.0);
    }

    #[test]
    fn sidebar_and_preview_keep_long_titles_to_their_edges() {
        for width in [1280.0, 820.0] {
            let mut s = State::new();
            seed_sessions(&mut s);
            let rt = rt(s, (width, 800.0));
            assert_text_within(&rt, "sidebar", 0.0);
            assert_text_within(&rt, "session-preview-card", 12.0);
            for row in rt.elements().iter().filter(|e| e.text.as_deref().is_some_and(|text| text.contains(LONG_SESSION))) {
                assert!(row.truncate, "sidebar title ellipsises: {:?}", row.text);
            }
        }
    }

    #[test]
    fn job_metrics_and_tokens_stay_inside_the_card_at_both_widths() {
        for width in [1280.0, 820.0] {
            let mut s = State::new();
            seed_job(&mut s);
            s.island.open_at(awui_view::island::Section::Activity);
            let rt = rt(s, (width, 1200.0));
            let detail = rt.elements().iter().position(|element| element.key.as_deref() == Some("job-detail"));
            if detail.is_some() { assert_detail_job_inside(&rt); }
            // The island holds the other 4 px of the 12.
            assert_text_within(&rt, "background-card", 8.0);
        }
    }

    #[test]
    fn race_branch_breaks_like_web_where_wrap_is_required() {
        for width in [1280.0, 820.0] {
            let mut s = State::new();
            seed_race(&mut s);
            let chat = s.races.race.as_ref().unwrap().members[0].chat_id.clone();
            let rt = rt(s, (width, 1200.0));
            let elements = rt.elements();
            let branch = elements.iter().find(|e| e.text.as_deref() == Some(LONG_BRANCH)).unwrap();
            assert!(branch.wrap, "web overflow-wrap:anywhere");
            assert_text_within(&rt, &format!("race-member-{chat}"), 6.0);
        }
    }
}
