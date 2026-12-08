//! The start screen's decisions, with no React (`src/web/start-screen.ts`, ported): when a send can go, what it
//! does instead when the setup is not there (a folder to ask for, a harness to wait on), and the words on it.
//! The screen supplies its setup; no storage, navigation, or harness launch lives here.

use crate::strings::trim_js;
use serde::{Deserialize, Serialize};

/// The capability bits the start screen reads. Missing bits read as an ordinary coding harness.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HarnessScope {
    pub supports_project_folders: bool,
    pub web_only: bool,
}

/// One harness the server knows, available or not.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HarnessOf {
    pub id: String,
    pub display_name: String,
    pub available: bool,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub capabilities: Option<HarnessScope>,
}

/// The setup the start screen's pure decisions read.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartSetup {
    /// Every harness the server knows, available or not; blocked reasons come from `reason`.
    pub harnesses: Vec<HarnessOf>,
    /// The chosen harness, or null when none exists at all.
    pub harness_id: Option<String>,
    /// The chosen folder's name, or null when none is chosen.
    pub workspace_name: Option<String>,
    /// The draft in the box, not trimmed.
    pub draft: String,
    /// Images from a share or prompt link; they go through the old "chat at once" path.
    pub images: f64,
    /// A send is already in flight.
    pub busy: bool,
}

/// What pressing the Send button does.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum StartAction {
    Send,
    #[serde(rename = "pick-folder")]
    PickFolder,
    Blocked(String),
}

impl Serialize for StartAction {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let mut object = serializer.serialize_map(Some(match self { Self::Blocked(_) => 2, _ => 1 }))?;
        match self {
            Self::Send => object.serialize_entry("kind", "send")?,
            Self::PickFolder => object.serialize_entry("kind", "pick-folder")?,
            Self::Blocked(reason) => { object.serialize_entry("kind", "blocked")?; object.serialize_entry("reason", reason)?; }
        }
        object.end()
    }
}

/// The question above the box, with the folder in its own span for colouring.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StartHeading {
    pub title: String,
    pub before: String,
    pub project: Option<String>,
    pub after: String,
}

/// Whether a harness's chats are scoped to a project folder (`projectScoped`). Unknown means project-scoped.
pub fn project_scoped(harnesses: &[HarnessOf], id: &str) -> bool {
    harnesses.iter().find(|harness| harness.id == id).and_then(|harness| harness.capabilities).map_or(true, |caps| caps.supports_project_folders)
}

/// The title above the box (`startHeading`). Awui asks anything without a folder.
pub fn start_heading(setup: &StartSetup) -> StartHeading {
    let name = setup.harnesses.iter().find(|harness| Some(&harness.id) == setup.harness_id.as_ref()).map_or("the agent", |harness| harness.display_name.as_str());
    if setup.harness_id.as_deref() == Some("awui") {
        return StartHeading { title: "Ask anything".into(), before: "Ask anything".into(), project: None, after: String::new() };
    }
    if let Some(workspace) = &setup.workspace_name {
        return StartHeading { title: format!("What should {name} do in {workspace}?"), before: format!("What should {name} do in "), project: Some(workspace.clone()), after: "?".into() };
    }
    StartHeading { title: format!("What should {name} work on?"), before: format!("What should {name} work on?"), project: None, after: String::new() }
}

/// Three things to try by harness, the start screen's only suggestions (`startExamples`).
pub fn start_examples(harness_id: Option<&str>) -> Vec<String> {
    let examples: &[&str] = if harness_id == Some("awui") {
        &["Summarise what this project does", "Find where a setting is read", "Explain one tricky function"]
    } else {
        &["Explain this project's structure", "Review the last change and list risks", "Find a bug and write a failing test"]
    };
    examples.iter().map(|text| (*text).to_string()).collect()
}

/// What the Send button says is wrong, or null when it can send (`startSendBlocked`).
pub fn start_send_blocked(setup: &StartSetup) -> Option<String> {
    if setup.busy { return Some("Starting the chat…".into()); }
    let Some(current) = setup.harnesses.iter().find(|harness| Some(&harness.id) == setup.harness_id.as_ref()) else { return Some("No harness is available.".into()) };
    if !current.available {
        return Some(current.reason.clone().unwrap_or_else(|| format!("{} is not installed.", current.display_name)));
    }
    if setup.images == 0.0 && trim_js(&setup.draft).is_empty() { return Some("Type a message first".into()); }
    None
}

/// What a send does: with no folder, ask for one; else create and send, carrying any attached images (`startAction`).
pub fn start_action(setup: &StartSetup) -> StartAction {
    if let Some(reason) = start_send_blocked(setup) { return StartAction::Blocked(reason); }
    // A projectless surface (the awui harness) sends without asking for a folder.
    if project_scoped(&setup.harnesses, setup.harness_id.as_deref().unwrap_or("")) && setup.workspace_name.is_none() { return StartAction::PickFolder; }
    StartAction::Send
}

/// Recent folders for the chip's menu, newest first, without the one already chosen (`recentForChip`).
pub fn recent_for_chip(recent: &[String], current_path: Option<&str>, limit: usize) -> Vec<String> {
    recent.iter().filter(|path| Some(path.as_str()) != current_path).take(limit).cloned().collect()
}

/// Construct the setup the screen holds, without owning its harness list (`startSetup`).
pub fn start_setup(harnesses: Vec<HarnessOf>, harness_id: Option<String>, workspace_name: Option<String>, draft: String, images: f64, busy: bool) -> StartSetup {
    StartSetup { harnesses, harness_id, workspace_name, draft, images, busy }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn fake() -> HarnessOf { HarnessOf { id: "fake".into(), display_name: "Fake".into(), available: true, reason: None, capabilities: None } }
    fn fake_b() -> HarnessOf { HarnessOf { id: "fake-b".into(), display_name: "Fake B".into(), available: false, reason: Some("fake-b is not installed.".into()), capabilities: None } }
    fn awui() -> HarnessOf { HarnessOf { id: "awui".into(), display_name: "Awui".into(), available: true, reason: None, capabilities: Some(HarnessScope { supports_project_folders: false, web_only: true }) } }
    fn setup(over: Value) -> StartSetup {
        let mut value = serde_json::to_value(start_setup(vec![fake(), fake_b()], Some("fake".into()), Some("alpha".into()), "hello".into(), 0.0, false)).unwrap();
        value.as_object_mut().unwrap().extend(over.as_object().unwrap().clone());
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn names_the_harness_and_the_folder() {
        let heading = start_heading(&setup(json!({})));
        assert_eq!(heading.title, "What should Fake do in alpha?");
        assert_eq!(heading.before, "What should Fake do in ");
        assert_eq!(heading.project.as_deref(), Some("alpha"));
        assert_eq!(heading.after, "?");
    }

    #[test]
    fn asks_what_to_work_on_without_a_folder() {
        let heading = start_heading(&setup(json!({"workspaceName":null})));
        assert_eq!(heading.title, "What should Fake work on?");
        assert_eq!(heading.project, None);
    }

    #[test]
    fn asks_anything_on_awui_with_no_folder() {
        let heading = start_heading(&setup(json!({"harnesses":[awui()],"harnessId":"awui","workspaceName":"home"})));
        assert_eq!(heading.title, "Ask anything");
        assert_eq!(heading.project, None);
    }

    #[test]
    fn lets_a_complete_draft_through() { assert_eq!(start_send_blocked(&setup(json!({}))), None); }

    #[test]
    fn lets_images_through_with_an_empty_draft() { assert_eq!(start_send_blocked(&setup(json!({"draft":"  ","images":2}))), None); }

    #[test]
    fn says_what_is_missing() {
        assert_eq!(start_send_blocked(&setup(json!({"draft":""}))).as_deref(), Some("Type a message first"));
        assert_eq!(start_send_blocked(&setup(json!({"harnesses":[fake_b()],"harnessId":"fake-b"}))).as_deref(), Some("fake-b is not installed."));
        assert_eq!(start_send_blocked(&setup(json!({"harnesses":[],"harnessId":null}))).as_deref(), Some("No harness is available."));
        assert_eq!(start_send_blocked(&setup(json!({"busy":true}))).as_deref(), Some("Starting the chat…"));
    }

    #[test]
    fn sends_when_the_setup_is_complete() { assert_eq!(start_action(&setup(json!({}))), StartAction::Send); }

    #[test]
    fn asks_for_a_folder_first_and_keeps_the_draft() { assert_eq!(start_action(&setup(json!({"workspaceName":null}))), StartAction::PickFolder); }

    #[test]
    fn does_not_need_a_folder_on_awui() { assert_eq!(start_action(&setup(json!({"harnesses":[awui()],"harnessId":"awui","workspaceName":null}))), StartAction::Send); }

    #[test]
    fn sends_attached_images_with_the_first_message() {
        assert_eq!(start_action(&setup(json!({"draft":"","images":1}))), StartAction::Send);
        assert_eq!(start_action(&setup(json!({"draft":"with pictures","images":1}))), StartAction::Send);
    }

    #[test]
    fn reports_a_block() { assert_eq!(start_action(&setup(json!({"draft":""}))), StartAction::Blocked("Type a message first".into())); }

    #[test]
    fn recent_folders_are_newest_first_at_most_six_without_the_chosen_one() {
        let recent = ["one", "two", "three", "four", "five", "six", "seven", "eight"].map(|name| format!("/a/{name}")).to_vec();
        assert_eq!(recent_for_chip(&recent, Some("/a/three"), 6), vec!["/a/one","/a/two","/a/four","/a/five","/a/six","/a/seven"]);
        assert!(recent_for_chip(&[], Some("/a/one"), 6).is_empty());
    }

    #[test]
    fn suggests_three_things_for_the_chosen_agent_without_editing_on_awui() {
        let coding = start_examples(Some("pi"));
        assert_eq!(coding.len(), 3);
        assert!(coding.iter().all(|line| line.len() > 10));
        for forbidden in ["edit", "fix", "test"] { assert!(!start_examples(Some("awui")).join(" ").to_ascii_lowercase().contains(forbidden)); }
        assert_ne!(start_examples(Some("awui")), coding);
    }
}
