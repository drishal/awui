//! Owner-only linked-computer calls. The server authenticates every mutation and response.
use awui_api as api;
use crate::client::{BringBackResult, Client, ClientError, ContinueOnResult};

impl Client {
    pub fn sessions_with_computers(&self) -> Result<api::SessionsOverview, ClientError> { self.decode(self.execute(api::endpoints::linked_sessions(), None)) }
    pub fn computers(&self) -> Result<api::ComputersResponse, ClientError> { self.decode(self.execute(api::endpoints::computers(), None)) }
    pub fn computer(&self, id: &str) -> Result<api::Computer, ClientError> { self.decode(self.execute(api::endpoints::computer(id), None)) }
    pub fn patch_computer_self(&self, patch: &api::SelfPatch) -> Result<api::SelfComputer, ClientError> { self.decode(self.execute(api::endpoints::patch_self(patch)?, None)) }
    pub fn open_pairing(&self, request: &api::PairingRequest) -> Result<api::PairingResponse, ClientError> { self.decode(self.execute(api::endpoints::open_pairing(request)?, None)) }
    pub fn close_pairing(&self) -> Result<(), ClientError> { self.discard(self.execute(api::endpoints::close_pairing(), None)) }
    pub fn link_computer(&self, code: &str) -> Result<api::Computer, ClientError> { self.decode(self.execute(api::endpoints::link_computer(&api::LinkRequest { code: code.into() })?, None)) }
    pub fn patch_computer(&self, id: &str, patch: &api::ComputerPatch) -> Result<api::Computer, ClientError> { self.decode(self.execute(api::endpoints::patch_computer(id, patch)?, None)) }
    pub fn unlink_computer(&self, id: &str) -> Result<(), ClientError> { self.discard(self.execute(api::endpoints::revoke_computer(id)?, None)) }
    pub fn delete_computer(&self, id: &str) -> Result<(), ClientError> { self.discard(self.execute(api::endpoints::delete_computer(id), None)) }
    pub fn computer_activity(&self, id: &str) -> Result<serde_json::Value, ClientError> { self.decode(self.execute(api::endpoints::computer_activity(id), None)) }
    pub fn nearby_computers(&self) -> Result<Vec<api::NearbyComputerResponse>, ClientError> { self.decode(self.execute(api::endpoints::nearby_computers(), None)) }
    /// Show the owner the comparison words returned by the peer's open pairing window.
    pub fn link_nearby_computer(&self, fingerprint: &str) -> Result<api::NearbyLinkResponse, ClientError> { self.decode(self.execute(api::endpoints::request_nearby_link(fingerprint)?, None)) }
    pub fn approve_link_request(&self, id: u64) -> Result<api::Computer, ClientError> { self.decode(self.execute(api::endpoints::approve_link_request(id)?, None)) }
    pub fn approve_terminal_request(&self, id: &str) -> Result<(), ClientError> { self.discard(self.execute(api::endpoints::approve_terminal_request(id)?, None)) }
    pub fn reject_link_request(&self, id: u64) -> Result<(), ClientError> { self.discard(self.execute(api::endpoints::reject_link_request(id)?, None)) }
    pub fn decline_terminal_request(&self, id: &str) -> Result<(), ClientError> { self.discard(self.execute(api::endpoints::decline_terminal_request(id)?, None)) }
    pub fn computer_presence(&self) -> Result<Vec<api::ComputerInfo>, ClientError> { self.decode(self.execute(api::endpoints::computer_presence(), None)) }
    pub fn remote_catalog(&self, computer: &str) -> Result<api::RemoteCatalogResponse, ClientError> { self.decode(self.execute(api::endpoints::remote_catalog(computer), None)) }
    /// Start a chat on a linked computer; the answer is `{chatId, snapshot}` for the proxy chat this server keeps.
    pub fn start_remote_chat(&self, computer: &str, workspace: &str, body: &serde_json::Value) -> Result<serde_json::Value, ClientError> { self.decode(self.execute(api::endpoints::start_remote_chat(computer, workspace, body)?, None)) }
    /// Continue this chat on a linked computer: the tree crosses as a verified bundle and the target opens its own session there.
    pub fn continue_on(&self, chat_id: &str, computer: &str, body: &serde_json::Value) -> Result<ContinueOnResult, ClientError> {
        let key = self.idempotency_key("POST", &format!("/api/chats/{chat_id}/computers/{computer}/continue"), body)?;
        self.decode(self.execute_at_with_body(api::endpoints::continue_on(chat_id, computer, body)?, &self.base(), Some(&key), body))
    }
    /// Fetch the work a continued chat did there back as one ref; the local tree and index are never touched.
    pub fn bring_back(&self, chat_id: &str, body: &serde_json::Value) -> Result<BringBackResult, ClientError> {
        let key = self.idempotency_key("POST", &format!("/api/chats/{chat_id}/bring-back"), body)?;
        self.decode(self.execute_at_with_body(api::endpoints::bring_back(chat_id, body)?, &self.base(), Some(&key), body))
    }
    pub fn open_remote_session(&self, computer: &str, session: &str) -> Result<serde_json::Value, ClientError> { self.decode(self.execute(api::endpoints::open_remote_session(computer, session)?, None)) }
}
