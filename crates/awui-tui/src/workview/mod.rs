//! Full-pane work views for the native client: Info, Active work, Terminal and Files.
//! Each pane owns its state, keys and rows under this module; the app's `WorkPane`
//! enum carries `Workview(crate::workview::WorkPaneState)` once the integrator wires
//! `open_work_pane`, `Action::Pane`, `App::tick` and `view::draw` (the hand-off names
//! the exact arms). Nothing here opens a second harness writer: every surface reads the
//! chat the app already subscribes to plus explicit awui-client GETs, and mutations go
//! through the server routes the browser uses.
pub mod active;
pub mod files;
pub mod info;
pub mod terminal;

use crate::app::{App, PaneKey, WorkView};

/// The wrapper enum one `WorkPane::Workview` variant carries. Each state is
/// self-contained: opening, keys, refresh and rows live in its own module, so the
/// shared app code only routes, never interprets a pane.
pub enum WorkPaneState {
    Info(info::State),
    Active(active::State),
    Terminal(terminal::State),
    Files(files::State),
}

/// One pane key press. `None` closes the pane (Esc/q on the top surface), the review
/// and git convention; `Some` keeps it open with the updated state.
pub fn handle(state: WorkPaneState, app: &mut App, key: PaneKey) -> Option<WorkPaneState> {
    match state {
        WorkPaneState::Info(inner) => info::handle(inner, app, key).map(WorkPaneState::Info),
        WorkPaneState::Active(inner) => active::handle(inner, app, key).map(WorkPaneState::Active),
        WorkPaneState::Terminal(inner) => terminal::handle(inner, app, key).map(WorkPaneState::Terminal),
        WorkPaneState::Files(inner) => files::handle(inner, app, key).map(WorkPaneState::Files),
    }
}

/// The rows one pane draws. The renderer owns the chrome; the pane owns the content.
pub fn view(state: &WorkPaneState, app: &App) -> WorkView {
    match state {
        WorkPaneState::Info(inner) => info::view(inner, app),
        WorkPaneState::Active(inner) => active::view(inner, app),
        WorkPaneState::Terminal(inner) => terminal::view(inner, app),
        WorkPaneState::Files(inner) => files::view(inner, app),
    }
}

/// The event-loop tick: the terminal pane drains its SSE socket and flushes ordered
/// writes; the read-only panes refresh on open or on an explicit `r`, never per tick.
pub fn tick(state: &mut WorkPaneState, app: &App) {
    if let WorkPaneState::Terminal(inner) = state {
        inner.tick(app);
    }
}
