//! The data side of `@file` and `/command` completion. Only a query that changes asks the server again;
//! errors leave the ordinary text in place, with a quiet notice instead of an offered false match.
use awui_client::Client;
use awui_view::commands::SlashCommand;
use crate::composer::Composer;

pub fn workspace(composer: &mut Composer, client: &Client, workspace_id: &str) {
    let Some(mention) = composer.mention() else {
        composer.files.query = None;
        composer.files.files.clear();
        return;
    };
    if composer.files.dismissed { return; }
    let query = mention.query;
    if composer.files.query.as_deref() == Some(query.as_str()) { return; }
    composer.set_file_query(query.clone());
    match client.project_files(workspace_id, &query) {
        Ok(files) => composer.set_files(&files),
        Err(_) => { /* A later changed query can try again; typing is never blocked on project listing. */ }
    }
}

/// `/btw`: a question beside this chat, in a tab of its own. Without one, the side chat named or the latest one.
pub fn side(app: &mut crate::app::App, question: &str, id: Option<&str>) -> bool {
    let Some(chat) = app.session.as_ref().map(|session| session.chat_id.clone()) else { app.notice = "Open a chat first.".into(); return false };
    let answer = match id { Some(id) => app.client.side_open(&chat, id), None => app.client.side_thread(&chat, question, None, Default::default()) };
    match answer.map_err(|error| error.to_string()).and_then(|snapshot| awui_view::session::Session::open(&app.base, &snapshot.chat_id)) {
        Ok(session) => { if id.is_none() { app.composer.clear(); } app.set_session_in_tab(session, true); true }
        Err(error) => { app.notice = format!("Could not open the side chat: {error}"); false }
    }
}

pub fn commands(client: &Client, chat_id: &str) -> Vec<SlashCommand> {
    client.chat_commands(chat_id).ok().and_then(|value| value.get("commands").cloned()).and_then(|value| serde_json::from_value::<Vec<SlashCommand>>(value).ok()).unwrap_or_default()
}
