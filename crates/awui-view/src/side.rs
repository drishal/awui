//! Pure selection rules for the chat beside and for checkpoint comparisons.
//! They mirror SidePane's picker and TimelineDialog's two endpoints, without IO.
use crate::session_groups::{ProjectSession, is_working, recency};
use serde::{Deserialize, Serialize};

/// Sessions that may be displayed beside the main one, live work first.
pub fn picker(sessions: &[ProjectSession], current_session: Option<&str>, current_chat: Option<&str>, query: &str) -> Vec<ProjectSession> {
    let query = query.trim().to_lowercase();
    let mut rows: Vec<ProjectSession> = sessions.iter().filter(|session| {
        session.archived != Some(true)
            && Some(session.id.as_str()) != current_session
            && session.live_chat_id.as_deref() != current_chat
            && (query.is_empty() || format!("{} {}", session.title, session.harness_id).to_lowercase().contains(&query))
    }).cloned().collect();
    rows.sort_by(|a, b| {
        let priority = |session: &ProjectSession| if session.live_chat_id.is_none() { 2 } else if is_working(session.status.as_ref()) { 0 } else { 1 };
        priority(a).cmp(&priority(b)).then_with(|| recency(b).total_cmp(&recency(a)))
    });
    rows.truncate(if query.is_empty() { 30 } else { 80 });
    rows
}

/// One end of the file comparison. The current work tree sorts after every checkpoint.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum End {
    Turn(u64),
    #[default]
    Now,
}
impl End {
    pub fn word(&self) -> String {
        match self { Self::Turn(turn) => turn.to_string(), Self::Now => "now".into() }
    }
    fn rank(&self) -> u64 {
        match self { Self::Turn(turn) => *turn, Self::Now => u64::MAX }
    }
}
/// As the web rail does: a point before the current end moves `from`; after it, `to`.
pub fn choose_end(from: &mut End, to: &mut End, picked: &End) {
    if picked.rank() < to.rank() { *from = picked.clone(); }
    else if picked.rank() > from.rank() { *to = picked.clone(); }
}

/// A restore receipt, good only for its one previous restore.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RestoreReceipt {
    pub tree: String,
    pub paths: Vec<String>,
}

/// Paths a restore preview has selected, with paths the person unchecked left alone.
pub fn selected_paths(files: &[serde_json::Value], skipped: &std::collections::BTreeSet<String>) -> Vec<String> {
    files.iter().filter_map(|file| file["path"].as_str()).filter(|path| !skipped.contains(*path)).map(str::to_string).collect()
}

/// The previous restore's tree and actual paths. Nothing is eligible if the server returned no undo tree.
pub fn restore_receipt(receipt: &serde_json::Value) -> Option<RestoreReceipt> {
    Some(RestoreReceipt {
        tree: receipt["undo"].as_str()?.to_string(),
        paths: receipt["files"].as_array()?.iter().filter_map(|file| file["path"].as_str().map(str::to_string)).collect(),
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn picker_excludes_the_main_session_and_orders_live_then_recent() {
        let rows = vec![
            ProjectSession { id: "p:main".into(), live_chat_id: Some("main-chat".into()), title: "Main".into(), ..Default::default() },
            ProjectSession { id: "p:working".into(), live_chat_id: Some("working-chat".into()), status: Some(awui_client::ChatStatus::Running), ..Default::default() },
            ProjectSession { id: "p:idle".into(), live_chat_id: Some("idle-chat".into()), ..Default::default() },
        ];
        assert_eq!(picker(&rows, Some("p:main"), Some("main-chat"), "").iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["p:working", "p:idle"]);
        assert!(picker(&rows, Some("p:main"), Some("main-chat"), "missing").is_empty());
    }
    #[test]
    fn a_point_moves_one_end_at_a_time() {
        let (mut from, mut to) = (End::Turn(2), End::Now);
        choose_end(&mut from, &mut to, &End::Turn(4));
        assert_eq!((from.clone(), to.clone()), (End::Turn(4), End::Now));
        choose_end(&mut from, &mut to, &End::Turn(1));
        assert_eq!((from.clone(), to.clone()), (End::Turn(1), End::Now));
        let (mut from, mut to) = (End::Turn(1), End::Turn(4));
        choose_end(&mut from, &mut to, &End::Turn(5));
        assert_eq!((from.clone(), to.clone()), (End::Turn(1), End::Turn(5)));
        choose_end(&mut from, &mut to, &End::Now);
        assert_eq!((from, to), (End::Turn(1), End::Now));
    }
    #[test]
    fn inverse_restore_uses_the_returned_files_and_undo_tree() {
        let value = serde_json::json!({"files":[{"path":"a.ts"},{"path":"new.ts"}],"undo":"sha"});
        let receipt = restore_receipt(&value).expect("receipt");
        assert_eq!(receipt.tree, "sha");
        assert_eq!(receipt.paths, ["a.ts", "new.ts"]);
        assert!(restore_receipt(&serde_json::json!({"files":[]})).is_none());
    }
}
