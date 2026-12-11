//! Target-side terminal calls. The shared service rechecks the caller's live grant and paths on every call.
use std::sync::Arc;
use awui_link::protocol::*;
use super::{Computers, local_host::{LocalComputerHost, refusal}};

pub(crate) enum TerminalCall { Input(TermInputRequest), Resize(TermResizeRequest), Close(TermCloseRequest), Detach(TermDetachRequest) }
impl TerminalCall { pub(crate) fn id(&self) -> &str { match self { Self::Input(request) => &request.term_id, Self::Resize(request) => &request.term_id, Self::Close(request) => &request.term_id, Self::Detach(request) => &request.term_id } } }
pub(crate) const TERMINAL_WAIT: std::time::Duration = std::time::Duration::from_secs(15);

impl LocalComputerHost {
    fn service(&self) -> Result<(Arc<Computers>, String), LinkError> {
        self.require(Capability::TermOpen)?;
        let caller = self.caller_of()?;
        let service = self.state.computers().cloned().ok_or_else(|| refusal(ErrorCode::Conflict, "Linked terminals are unavailable"))?;
        Ok((service, caller))
    }

    pub(crate) async fn term_open_call(&self, request: TermOpenRequest) -> Result<TermOpenResponse, LinkError> {
        let (service, caller) = self.service()?;
        if !(10..=400).contains(&request.cols) || !(4..=120).contains(&request.rows) { return Err(refusal(ErrorCode::InvalidParams, "Terminal dimensions must be 10-400 columns and 4-120 rows")); }
        // A receipt is still a current folder request: reauthorize its path before looking it up.
        let cwd = super::asks::require_path(&self.state, &self.grant, Some(&caller), Capability::TermOpen, "term.open", std::path::Path::new(&request.cwd)).await?;
        if !tokio::fs::metadata(&cwd).await.map(|metadata| metadata.is_dir()).unwrap_or(false) { return Err(refusal(ErrorCode::Forbidden, "A terminal folder must be an existing directory")); }
        let (shell, home) = self.state.launch_environment();
        service.open_terminal(caller, cwd, &request, shell, home, self.grant.max_tasks)
    }

    pub(crate) async fn term_input_call(&self, request: TermInputRequest) -> Result<(), LinkError> {
        let (service, caller) = self.service()?;
        service.mutate_terminal(caller, self, TerminalCall::Input(request)).await
    }

    pub(crate) async fn term_resize_call(&self, request: TermResizeRequest) -> Result<(), LinkError> {
        let (service, caller) = self.service()?;
        service.mutate_terminal(caller, self, TerminalCall::Resize(request)).await
    }

    pub(crate) async fn term_close_call(&self, request: TermCloseRequest) -> Result<(), LinkError> {
        let (service, caller) = self.service()?;
        service.mutate_terminal(caller, self, TerminalCall::Close(request)).await
    }

    pub(crate) async fn term_detach_call(&self, request: TermDetachRequest) -> Result<(), LinkError> {
        let (service, caller) = self.service()?;
        service.mutate_terminal(caller, self, TerminalCall::Detach(request)).await
    }

    pub(crate) async fn term_list_call(&self) -> Result<TermListResponse, LinkError> {
        let (service, caller) = self.service()?;
        service.authorize_terminal(&caller, self, None).await?;
        Ok(service.terms.lock().unwrap_or_else(|error| error.into_inner()).list(&caller))
    }

    pub(crate) async fn term_poll_call(&self, request: TermAttachRequest, request_id:u64) -> Result<TermAttachResponse, LinkError> {
        let (service, caller) = self.service()?;
        let cwd = service.terminal_path(&caller, &request.term_id)?;
        service.authorize_terminal(&caller, self, Some(&cwd)).await?;
        let (mut answer, _pending, mut lease) = service.attach_for_poll(caller.clone(), &request, request_id)?;
        if answer.output.is_empty() && request.wait.unwrap_or(false) {
            // Retain the same generation while checking whether any retained event arrived.
            let event = tokio::time::timeout(TERMINAL_WAIT, lease.live.recv()).await.ok().flatten();
            if let Some(event) = event {
                match event {
                    crate::terminal::TerminalEvent::Data(data) => frames.push(super::terms::TerminalFrame { seq: request.after_seq + 1, data, exit: None }),
                    crate::terminal::TerminalEvent::Exit(code) => frames.push(super::terms::TerminalFrame { seq: request.after_seq + 1, data: Vec::new(), exit: Some(code) }),
                }
                answer.output.extend(frames.into_iter().map(|frame| frame.wire()));
            }
        }
        answer.replayed = answer.output.last().map_or(request.after_seq, |frame| frame.seq);
        drop(lease);
        Ok(answer)

    }
}
