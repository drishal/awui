//! The past-prompt and server-content commands as data, so the palette, a key and a future pane all
//! route one enum. A command either does its work now or returns the rows a surface must draw; no
//! outcome claims success before the server answered.
use crate::app::App;
use crate::conversation_ops::{self, CopyWhat};
use crate::request_pane::{self, Pane};

/// Everything the palette grew beyond navigation. The prompt-numbered commands name the route's own
/// 1-based count, so a transcript chip and the palette's "last message" are the same call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Command {
    Retry { through: u64 },
    Edit { through: u64 },
    Fork { through: u64 },
    CopyAnswer,
    CopyTurn,
    Timing { through: u64 },
    Usage { days: u32 },
    OpenFile { path: String },
    RefreshPanel,
    RefreshModels,
}

/// What a command did, or what its caller must draw. Only `Done` is a finished mutation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Done(String),
    Failed(String),
    /// Clipboard text the caller writes with `conversation_ops::osc52`; the label names the notice.
    Copied { label: String, text: String },
    /// A prompt loaded for editing; the caller opens its editor over the text.
    Edit { through: u64 },
    /// Read-only server content for a pane the caller owns.
    Pane(Pane),
}

impl Command {
    /// Stable id, the palette's item key.
    pub fn id(&self) -> &'static str {
        match self {
            Self::Retry { .. } => "retry",
            Self::Edit { .. } => "edit",
            Self::Fork { .. } => "fork",
            Self::CopyAnswer => "copy-answer",
            Self::CopyTurn => "copy-turn",
            Self::Timing { .. } => "timing",
            Self::Usage { .. } => "usage",
            Self::OpenFile { .. } => "open-file",
            Self::RefreshPanel => "refresh",
            Self::RefreshModels => "refresh-models",
        }
    }

    /// The palette label; the prompt-numbered rows keep atui's wording.
    pub fn label(&self) -> String {
        match self {
            Self::Retry { .. } => "Retry the last message".into(),
            Self::Edit { .. } => "Edit the last message".into(),
            Self::Fork { .. } => "Fork this chat into a new tab".into(),
            Self::CopyAnswer => "Copy the last answer".into(),
            Self::CopyTurn => "Copy the last turn as Markdown".into(),
            Self::Timing { .. } => "Timing of the last turn".into(),
            Self::Usage { .. } => "Usage across chats".into(),
            Self::OpenFile { path } => format!("Open {path}"),
            Self::RefreshPanel => "Refresh this chat and the session list".into(),
            Self::RefreshModels => "Refresh models".into(),
        }
    }

    /// Search words the palette ranks the row by.
    pub fn hint(&self) -> &'static str {
        match self {
            Self::Retry { .. } | Self::Edit { .. } => "rerun replace rewind branch fork",
            Self::Fork { .. } => "branch session copy tab",
            Self::CopyAnswer => "clipboard osc52",
            Self::CopyTurn => "markdown clipboard osc52 export",
            Self::Timing { .. } => "waterfall slow speed duration steps calls",
            Self::Usage { .. } => "tokens cost spend cache models harnesses",
            Self::OpenFile { .. } => "view read source path file",
            Self::RefreshPanel => "reload refetch stale sessions",
            Self::RefreshModels => "reload default list catalogue",
        }
    }

    /// Why the command cannot run now, or `None` when it can.
    pub fn availability(&self, app: &App) -> Option<String> {
        match self {
            Self::Retry { through } | Self::Edit { through } => {
                if conversation_ops::prompt(app, *through).is_none() {
                    return Some("That prompt is no longer in this chat".into());
                }
                conversation_ops::branch_reason(app, *through)
            }
            Self::Fork { through } => {
                let Some(session) = app.session.as_ref() else { return Some("Open a chat first".into()) };
                if !session.capability("supportsFork") {
                    return Some("This chat cannot fork".into());
                }
                if app.folded.as_ref().is_some_and(|folded| folded.working) {
                    return Some("Wait until the agent is idle".into());
                }
                (conversation_ops::prompt(app, *through).is_none()).then(|| "That prompt is no longer in this chat".into())
            }
            Self::CopyAnswer | Self::CopyTurn => conversation_ops::last_done(app).is_none().then(|| "No finished turn to copy".into()),
            Self::Timing { through } => (conversation_ops::prompt(app, *through).is_none()).then(|| "That prompt is no longer in this chat".into()),
            Self::Usage { .. } => None,
            Self::OpenFile { .. } => conversation_ops::workspace_id(app).is_none().then(|| "This chat names no project".into()),
            Self::RefreshPanel => None,
            Self::RefreshModels => app.session.is_none().then(|| "Open a chat first".into()),
        }
    }

    /// Run it. A server refusal is `Failed`, never a notice pretending the work happened.
    pub fn run(self, app: &mut App) -> Outcome {
        if let Some(reason) = self.availability(app) {
            return Outcome::Failed(reason);
        }
        match self {
            Self::Retry { through } => match conversation_ops::prompt(app, through) {
                Some(prompt) => match conversation_ops::rerun(app, &prompt, &prompt.text) {
                    Ok(message) => Outcome::Done(message),
                    Err(error) => Outcome::Failed(error),
                },
                None => Outcome::Failed("That prompt is no longer in this chat".into()),
            },
            Self::Edit { through } => Outcome::Edit { through },
            Self::Fork { through } => match conversation_ops::fork(app, through) {
                Ok(message) => Outcome::Done(message),
                Err(error) => Outcome::Failed(error),
            },
            Self::CopyAnswer | Self::CopyTurn => {
                let what = if matches!(self, Self::CopyAnswer) { CopyWhat::Answer } else { CopyWhat::Turn };
                match conversation_ops::copy(app, what) {
                    Ok((label, text)) => Outcome::Copied { label, text },
                    Err(error) => Outcome::Failed(error),
                }
            }
            Self::Timing { through } => Outcome::Pane(request_pane::timing(app, through)),
            Self::Usage { days } => Outcome::Pane(request_pane::usage(app, days)),
            Self::OpenFile { path } => Outcome::Pane(request_pane::file(app, &path)),
            Self::RefreshPanel => match conversation_ops::refresh(app) {
                Ok(message) => Outcome::Done(message),
                Err(error) => Outcome::Failed(error),
            },
            Self::RefreshModels => match conversation_ops::refresh_models(app) {
                Ok(message) => Outcome::Done(message),
                Err(error) => Outcome::Failed(error),
            },
        }
    }
}
