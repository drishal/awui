//! Shared linked-terminal service: target grants, PTY fan-out, replay, and viewer cleanup.
use std::{path::{Path, PathBuf}, sync::Arc};
use awui_link::{grants::Grant, protocol::*};
use super::{Computers, local_host::LocalComputerHost, terms};

impl Computers {
    pub(crate) fn fresh_terminal_grant(&self, caller: &str) -> Result<Grant, LinkError> {
        awui_link::manager::parse_fingerprint(caller).ok_or_else(|| LinkError::new(ErrorCode::Forbidden, "The linked caller is unknown"))?;
        self.local_record(caller).map(|record| record.grant).filter(|grant| grant.allows(Capability::TermOpen)).ok_or_else(|| LinkError::new(ErrorCode::Forbidden, "This computer's grant does not allow terminals"))
    }

    pub(crate) async fn authorize_terminal(&self, caller: &str, host: &LocalComputerHost, cwd: Option<&Path>) -> Result<(), LinkError> {
        let grant = self.fresh_terminal_grant(caller)?;
        let host = LocalComputerHost::named(host.state.clone(), grant, "Linked target").with_caller(caller.into());
        let Some(cwd) = cwd else { return Ok(()); };
        // Persisted grant and workspace-root confinement is checked afresh on every terminal operation.
        super::asks::require_path(&host.state, &host.grant, Some(caller), Capability::TermOpen, "term.check", cwd).await.map(|_| ())
    }

    pub(crate) fn term_receipt(&self, caller: &str, request: &TermOpenRequest) -> Result<Option<TermOpenResponse>, LinkError> {
        self.fresh_terminal_grant(caller)?;
        self.terms.lock().unwrap_or_else(|error| error.into_inner()).idempotent_open(caller, request)
    }

    pub(crate) async fn open_terminal(self: &Arc<Self>, caller: String, cwd: PathBuf, request: &TermOpenRequest, shell: Option<String>, home: Option<String>, max_tasks: Option<usize>) -> Result<TermOpenResponse, LinkError> {
        let response = {
            let mut terms = self.terms.lock().unwrap_or_else(|error| error.into_inner());
            terms.open(&caller, cwd, request, self.state.terminals(), shell, home, max_tasks)?
        };
        if let Some(terminal) = self.state.terminals().get(&response.term_id) {
            let terms = self.terms.clone();
            let id = response.term_id.clone();
            let mut receiver = terminal.subscribe();
            let task = tokio::spawn(async move {
                loop {
                    match receiver.recv().await {
                        Ok(event) => terms.lock().unwrap_or_else(|error| error.into_inner()).output(&id, event),
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                            // A dropped live receiver cannot silently fabricate an ordered continuation. Its next attach gets a gap.
                            let mut terms = terms.lock().unwrap_or_else(|error| error.into_inner());
                            terms.truncate_replay(&id);
                        }
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                    }
                }
            });
            self.terminal_jobs.lock().unwrap_or_else(|error| error.into_inner()).insert(response.term_id.clone(), task.abort_handle());
        }
        Ok(response)
    }

    pub(crate) fn terminal_path(&self, caller: &str, id: &str) -> Result<PathBuf, LinkError> {
        self.terms.lock().unwrap_or_else(|error| error.into_inner()).terminal_cwd(caller, id)
    }

    pub(crate) async fn mutate_terminal(&self, caller: String, host: &LocalComputerHost, call: super::local_terms::TerminalCall) -> Result<(), LinkError> {
        let cwd = self.terms.lock().unwrap_or_else(|error| error.into_inner()).terminal_cwd(&caller, call.id())?;
        self.authorize_terminal(&caller, host, Some(&cwd)).await?;
        let mut terms = self.terms.lock().unwrap_or_else(|error| error.into_inner());
        match call {
            super::local_terms::TerminalCall::Input(request) => terms.input(&caller, &request),
            super::local_terms::TerminalCall::Resize(request) => terms.resize(&caller, &request),
            super::local_terms::TerminalCall::Close(request) => terms.close(&caller, &request),
            super::local_terms::TerminalCall::Detach(request) => terms.detach(&caller, &request),
        }
    }

    pub(crate) async fn attach_for_poll(&self, caller: String, request: &TermAttachRequest) -> Result<(Vec<terms::TerminalFrame>, tokio::sync::mpsc::Receiver<crate::terminal::TerminalEvent>, bool), LinkError> {
        let (response, frames, receiver, _) = self.terms.lock().unwrap_or_else(|error| error.into_inner()).attach(&caller, request)?;
        Ok((frames, receiver, response.gap))
    }


    pub(crate) fn shutdown_terminals(&self) {
        self.terminal_jobs.lock().unwrap_or_else(|error| error.into_inner()).drain().for_each(|(_, job)| job.abort());
        self.terms.lock().unwrap_or_else(|error| error.into_inner()).shutdown();
    }

    #[doc(hidden)]
    pub fn terminal_lifecycle(&self) -> Vec<(String, bool, bool)> { self.terms.lock().unwrap_or_else(|error| error.into_inner()).lifecycle() }
    pub fn reap_terminals_now(&self) { self.terms.lock().unwrap_or_else(|error| error.into_inner()).reap(); }
    #[doc(hidden)]
    pub fn reap_terminals_at(&self, now: i64) { self.terms.lock().unwrap_or_else(|error| error.into_inner()).reap_at(now); }
}
