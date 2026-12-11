//! Target-side terminal calls. The shared service rechecks the caller's live grant and paths on every call.
use std::sync::Arc;
use awui_link::protocol::*;
use super::{Computers, local_host::{LocalComputerHost, refusal}};

pub(crate) enum TerminalCall { Input(TermInputRequest), Resize(TermResizeRequest), Close(TermCloseRequest), Detach(TermDetachRequest) }
impl TerminalCall { pub(crate) fn id(&self) -> &str { match self { Self::Input(request) => &request.term_id, Self::Resize(request) => &request.term_id, Self::Close(request) => &request.term_id, Self::Detach(request) => &request.term_id } } }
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
        if let Some(response) = service.term_receipt(&caller, &request)? { return Ok(response); }
        let cwd = super::asks::require_path(&self.state, &self.grant, Some(&caller), Capability::TermOpen, "term.open", std::path::Path::new(&request.cwd)).await?;
        if !tokio::fs::metadata(&cwd).await.map(|metadata| metadata.is_dir()).unwrap_or(false) { return Err(refusal(ErrorCode::Forbidden, "A terminal folder must be an existing directory")); }
        let (shell, home) = self.state.launch_environment();
        service.open_terminal(caller, cwd, &request, shell, home, self.grant.max_tasks).await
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

    pub(crate) async fn term_poll_call(&self, request: TermAttachRequest) -> Result<TermAttachResponse, LinkError> {
        let (service, caller) = self.service()?;
        let cwd = service.terminal_path(&caller, &request.term_id)?;
        service.authorize_terminal(&caller, self, Some(&cwd)).await?;
        let (frames, mut live, gap) = service.attach_for_poll(caller.clone(), &request).await?;
        let mut output: Vec<TermOutputFrame> = frames.into_iter().map(|frame| {
            use base64::Engine as _;
            TermOutputFrame { seq: frame.seq, data: base64::engine::general_purpose::STANDARD.encode(frame.data), code: None }
        }).collect();
        if output.is_empty() && request.wait.unwrap_or(false) {
            let event = tokio::time::timeout(std::time::Duration::from_secs(20), live.recv()).await.ok().flatten();
            if let Some(event) = event {
                use base64::Engine as _;
                match event {
                    crate::terminal::TerminalEvent::Data(data) => output.push(TermOutputFrame { seq: request.after_seq + 1, data: base64::engine::general_purpose::STANDARD.encode(data), code: None }),
                    crate::terminal::TerminalEvent::Exit(code) => output.push(TermOutputFrame { seq: request.after_seq + 1, data: String::new(), code }),
                }
            }
        }
        // The poll receiver belongs only to this request. Its drop detaches this viewer, never the shell.
        service.terms.lock().unwrap_or_else(|error| error.into_inner()).detach(&caller, &TermDetachRequest { term_id: request.term_id, viewer_id: request.viewer_id })?;
        Ok(TermAttachResponse { replayed: output.len() as u64, gap, output })
    }
}
