//! Typed R2 worker replies: destination, chat id, and turn identity travel with each operation.
//! Only Session opening leads to a new live stream; success notices and errors do not create transcripts.
use serde_json::{json, Value};
use awui_view::side::End;
use crate::session::Session;
use crate::{State, timeline_ui, session};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Destination { Main, Side }

pub enum SideRequest {
    Send(String, crate::composer_send::SendMode),
    Config(Value),
    Stop,
    Approval { id: String, request: serde_json::Value, answer: crate::session::Answer },
}
pub struct SideAnswer {
    pub chat_id: String,
    /// What its draft is kept by once another chat is beside.
    pub key: String,
    pub request: SideRequest,
    pub result: Result<(), String>,
}
pub enum Reply {
    SideAction(SideAnswer),
    WorkerPlan(crate::worker_plan_ui::PlanReply),
    SideForm(crate::side_ui::FormReply),
    /// One agent's models, for the Compare dialog's runs.
    CompareModels { seq: u64, harness: String, result: Result<awui_client::ModelCatalog, String> },
    /// A side chat was discarded, by its durable id.
    SideGone { id: String, result: Result<(), String> },
    /// A side question answered: with the draft a `/btw` left and the chat it came from.
    SideAsked { serial: u64, sent: Option<(String, crate::lanes::Sent)>, session: Result<crate::chat_page::Opened, String> },
    Open { destination: Destination, serial: u64, source: String, session: Result<crate::chat_page::Opened, String> },
    /// A sidebar row's chat opened on a worker (a resume POST can take seconds while its harness
    /// starts), so the UI thread keeps drawing and answering Wayland while it waits.
    RowOpen { serial: u64, row_id: String, opened: Result<crate::chat_page::Opened, String> },
    /// The sidebar's list, read again after a change this window made.
    Listing(awui_view::session_groups::SessionsOverview),
    Handoff { source: String, target: awui_api::HarnessStatus, bootstrap: Result<awui_client::Bootstrap, String>, models: Result<Value, String>, limits: Result<Value, String> },
    Targets { source: String, own: String, bootstrap: Result<awui_client::Bootstrap, String> },
    /// The linked computers a continue-on choice offers, and (by computer id) the catalogue one answers with.
    ContinueComputers { source: String, result: Result<awui_client::ComputersResponse, String> },
    ContinueCatalog { source: String, computer: String, result: Result<awui_client::RemoteCatalogResponse, String> },
    /// A continue-on transfer landed: its proxy chat, opened on arrival. A bring-back's ref is a toast.
    Continued { source: String, result: Result<Result<crate::chat_page::Opened, String>, String> },
    BroughtBack { source: String, result: Result<awui_client::BringBackResult, String> },
    Points { chat_id: String, result: Result<Value, String> },
    Compare { chat_id: String, preview: bool, from: u64, to: End, result: Result<Value, String> },
    Restore { result: Result<Value, String>, fork: Result<Option<awui_api::ChatSnapshot>, String> },
    PutBack(Result<Value, String>),
    /// The answer row's Fork from here: the forked chat's snapshot, opened on arrival.
    Fork(Result<awui_api::ChatSnapshot, String>),
    /// One chat's second-opinion records, bound to the chat they were read for.
    Opinions { chat_id: String, result: Result<Vec<awui_api::SecondOpinion>, String> },
    /// A second opinion just asked for: its record and the chat that answers it.
    OpinionAsk(Result<awui_api::SecondOpinionResult, String>),
    Handover { handed: bool, result: Result<awui_api::ResumeCommand, String>, pick: awui_view::session_groups::ProjectSession },
    Reclaim(Result<Session, String>),

    Stop(Result<(), String>),
}
pub struct Operations {
    pub tx: std::sync::mpsc::Sender<Reply>,
    pub rx: std::sync::mpsc::Receiver<Reply>,
    /// Each later open invalidates the previous choice; the source chat id binds the response too.
    pub expected: [u64; 2],
}
impl Default for Operations {
    fn default() -> Self {
        let (tx, rx) = std::sync::mpsc::channel();
        Self { tx, rx, expected: [0, 2] }
    }
}
impl Operations {
    pub fn spawn(&mut self, job: impl FnOnce(std::sync::mpsc::Sender<Reply>) + Send + 'static) {
        let tx = self.tx.clone();
        std::thread::spawn(move || job(tx));
    }
    pub fn bump(&mut self, destination: Destination) {
        self.expected[destination as usize] = self.expected[destination as usize].wrapping_add(1);
    }
}
impl State {
    pub(super) fn open_side_chat(&mut self, chat_id: &str) {
        let Some((base, expected, source)) = self.new_open(Destination::Side) else { return };
        self.side.leave();
        (self.side.parent, self.side.target) = (None, None);
        self.side.opening = Some("that chat".into());
        self.side.heading = Some(crate::side_tabs_ui::Beside { chat: chat_id.into(), title: "Chat".into(), ..Default::default() });
        crate::side_ui::show(self);
        let id = chat_id.to_string();
        self.ops.spawn(move |out| {
            let session = Session::open(&base, &id);
            let _ = out.send(Reply::Open { destination: Destination::Side, serial: expected, source, session: crate::chat_page::opened(session) });
        });
    }
    /// Ask the form's question of whoever it picked.
    pub(crate) fn ask_side(&mut self) { self.send_side_question(Default::default(), None); }

    /// The question on its way. A `/btw` gives what is attached and the whole draft it left, to come back if it is refused.
    pub(crate) fn send_side_question(&mut self, attached: serde_json::Map<String, Value>, sent: Option<(String, crate::lanes::Sent)>) {
        if self.side_question.busy { return; }
        let turn = self.side_question.turn;
        let mut body = self.side_question.changed();
        let prompt = self.side_question.text.text.trim().to_string();
        if prompt.is_empty() { return; }
        let Some((base, serial, _)) = self.new_open(Destination::Side) else { return };
        let Some(main) = self.session.as_ref() else { return };
        let chat = main.chat_id.clone();
        self.side_question.busy = true;
        self.side_question.asked = serial;
        self.side_question.error = None;
        self.side.opening = Some("your question".into());
        self.ops.spawn(move |out| {
            let opened = awui_client::Client::new(&base).map_err(|e| e.to_string()).and_then(|client| {
                // An older server would ask the question without them, unsaid.
                if !attached.is_empty() && client.bootstrap().map_err(|e| e.to_string())?.extra.get("features").is_none_or(|features| features["sideChatAttachments"] != true) {
                    return Err("this server cannot take an attachment with a side question; update it, or remove the attachment".into());
                }
                body.extend(attached);
                client.side_thread(&chat, &prompt, turn, body).map_err(|e| e.to_string())
            }).and_then(|snapshot| Session::open(&base, &snapshot.chat_id));
            let _ = out.send(Reply::SideAsked { serial, sent, session: crate::chat_page::opened(opened) });
        });
    }

    pub(crate) fn show_turn_timing(&mut self, side: bool, index: usize) {
        self.timeline.turn = Some(index);
        self.timeline.side = side;
        self.timeline.open = true;
    }

    pub(crate) fn open_handoff(&mut self, target: String) {
        if !self.session.as_ref().is_some_and(|session| session.value["sessionId"].is_string()) { return; }
        let Some(session) = &self.session else { return };
        let base = session.base.clone();
        let source = session.chat_id.clone();
        let workspace = session.workspace_id();
        let _task = target.clone();
        self.ops.spawn(move |out| {
            let Some(client) = awui_client::Client::new(&base).ok() else { return };
            let bootstrap = client.bootstrap().map_err(|e| e.to_string());
            let Some(target) = bootstrap.as_ref().ok().and_then(|b| b.harnesses.iter().find(|h| h.id == _task).cloned()) else { return };
            let models = client.harness_models_raw(&target.id, &workspace).map_err(|e| e.to_string());
            let limits = client.limits().map_err(|e| e.to_string());
            let _ = out.send(Reply::Handoff { source, target, bootstrap, models, limits });
        });
    }

    pub(crate) fn start_handoff(&mut self) {
        if self.handoff.busy || self.base.is_none() { return; }
        let Some(target) = self.handoff.target.clone() else { return };
        let Some(session) = &self.session else { return };
        let base = session.base.clone();
        let source = session.chat_id.clone();
        let options = self.handoff.options();
        let prompt = self.draft.text.clone();
        self.handoff.busy = true;
        self.handoff.at = self.now;
        self.handoff.error = None;
        // A linked destination transfers through the continue route instead: the tree crosses
        // as a verified bundle, the target opens its own session in the resulting worktree.
        if self.handoff.linked {
            let Some(computer) = self.handoff.computer.clone().filter(|_| self.handoff_computer_ready()) else { self.handoff.busy = false; return };
            let body = self.handoff.continue_body(Some(&prompt));
            self.ops.spawn(move |out| {
                let result = awui_client::Client::new(&base).map_err(|e| e.to_string()).and_then(|client| client.continue_on(&source, &computer, &body).map_err(|e| e.to_string())).map(|made| {
                    crate::chat_page::opened(match serde_json::to_value(&made.snapshot) {
                        Ok(snapshot) if snapshot.get("computer").is_some() => Session::from_remote(&base, &made.chat_id, snapshot),
                        _ => Session::open(&base, &made.chat_id),
                    })
                });
                let _ = out.send(Reply::Continued { source, result });
            });
            return;
        }
        self.ops.bump(Destination::Main);
        let serial = self.ops.expected[Destination::Main as usize];
        let was_running = self.working;
        self.ops.spawn(move |out| {
            let result = match awui_client::Client::new(&base) {
                Ok(client) => match client.handoff(&source, &target.id, &options, &prompt) {
                    Ok(done) => Session::open(&base, &done.chat_id),
                    Err(error) => Err(awui_view::handoff::handoff_failure_text(&target.display_name, &failure_value(error), was_running)),
                },
                Err(error) => Err(error.to_string()),
            };
            let _ = out.send(Reply::Open { destination: Destination::Main, serial, source, session: crate::chat_page::opened(result) });
        });
    }

    /// A remote transfer may start only when its chosen computer can take the chat and names a repository.
    fn handoff_computer_ready(&self) -> bool {
        self.handoff.destination().is_some_and(|d| awui_view::handoff::continue_destinations(std::slice::from_ref(d))[0].blocked.is_none())
            && self.handoff.missing().is_none() && !self.handoff.target_repo.text.as_str().trim().is_empty()
    }

    /// The linked computers this dialog can offer, read each time it opens.
    fn read_continue_computers(&mut self) {
        let Some(session) = &self.session else { return };
        let base = session.base.clone();
        let source = session.chat_id.clone();
        self.ops.spawn(move |out| {
            let result = awui_client::Client::new(&base).map_err(|e| e.to_string()).and_then(|client| client.computers().map_err(|e| e.to_string()));
            let _ = out.send(Reply::ContinueComputers { source, result });
        });
    }

    /// "Continue on…" was chosen.
    pub(crate) fn open_continue_destinations(&mut self) {
        self.handoff.linked = true;
        // One first allowed computer, so the reveal shows a ready choice.
        if self.handoff.computer.is_none() {
            self.handoff.computer = awui_view::handoff::continue_destinations(&self.handoff.computers).into_iter().find(|choice| choice.blocked.is_none()).map(|choice| choice.id);
            self.read_continue_catalog();
        }
    }

    /// The chosen computer's catalogue: its folders as suggestions and its harnesses, one read per computer.
    pub(crate) fn read_continue_catalog(&mut self) {
        let Some(computer) = self.handoff.computer.clone() else { return };
        if self.handoff_catalog_read_for.as_deref() == Some(computer.as_str()) { return; }
        let Some(session) = &self.session else { return };
        let base = session.base.clone();
        let source = session.chat_id.clone();
        self.handoff_catalog_read_for = Some(computer.clone());
        self.handoff.remote_folders.clear();
        self.handoff.remote_harnesses = None;
        self.handoff.target_repo.clear();
        self.ops.spawn(move |out| {
            let result = awui_client::Client::new(&base).map_err(|e| e.to_string()).and_then(|client| client.remote_catalog(&computer).map_err(|e| e.to_string()));
            let _ = out.send(Reply::ContinueCatalog { source, computer, result });
        });
    }

    /// Bring a continued chat's work back as one ref; the local tree and index are never touched. The
    /// request names the remote proxy chat; the reply is bound to the chat on screen that asked.
    pub(crate) fn bring_back(&mut self) {
        let Some(chat_id) = self.session.as_ref().map(|session| session.chat_id.clone()) else { return };
        self.bring_back_chat(chat_id);
    }

    /// The same for the source chat's notice: its action names the continued chat's proxy id.
    pub(crate) fn bring_back_chat(&mut self, remote: String) {
        let Some(session) = &self.session else { return };
        if self.bring_back_busy { return; }
        let base = session.base.clone();
        let source = session.chat_id.clone();
        self.bring_back_busy = true;
        self.ops.spawn(move |out| {
            let result = awui_client::Client::new(&base).map_err(|e| e.to_string()).and_then(|client| client.bring_back(&remote, &serde_json::json!({})).map_err(|e| e.to_string()));
            let _ = out.send(Reply::BroughtBack { source, result });
        });
    }
    pub(crate) fn side_request(&mut self, request: SideRequest) {
        let Some(session) = self.side.session.as_ref() else { return };
        let base = session.base.clone();
        let (chat_id, key) = (session.chat_id.clone(), crate::side_ui::session_key(&session.value));
        self.ops.spawn(move |out| {
            let result = (|| match awui_client::Client::new(&base) {
                Ok(client) => match &request {
                    SideRequest::Send(text, mode) => client.send_message_mode(&chat_id, text, mode.as_str()).map_err(|error| error.to_string()),
                    SideRequest::Config(patch) => client.patch_config(&chat_id, patch).map(|_| ()).map_err(|error| error.to_string()),
                    SideRequest::Stop => client.stop(&chat_id).map_err(|error| error.to_string()),
                    SideRequest::Approval { id, request, answer } => {
                        let wire: Result<awui_api::InteractionAnswer, String> = match answer {
                            crate::session::Answer::Approve if request["kind"].as_str() == Some("confirm") => Ok(awui_api::InteractionAnswer::Confirm { confirmed: true }),
                            crate::session::Answer::Deny if request["kind"].as_str() == Some("confirm") => Ok(awui_api::InteractionAnswer::Confirm { confirmed: false }),
                            crate::session::Answer::Approve => Ok(awui_api::InteractionAnswer::Select { value: "Approve".into() }),
                            crate::session::Answer::Deny => Ok(awui_api::InteractionAnswer::Select { value: "Deny".into() }),
                            crate::session::Answer::Choice(value) => Ok(awui_api::InteractionAnswer::Select { value: value.clone() }),
                            // A side chat dismisses what it cannot draw a field for: the main card owns typing.
                            crate::session::Answer::Cancel | crate::session::Answer::DenyWithReason(_) | crate::session::Answer::Input(_) | crate::session::Answer::Editor(_) | crate::session::Answer::Form(_) => Ok(awui_api::InteractionAnswer::Cancel),
                        };
                        match wire {
                            Ok(wire) => client.answer_request_with(&chat_id, id, &wire, match answer { crate::session::Answer::DenyWithReason(reason) => Some(reason.as_str()), _ => None }).map_err(|error| error.to_string()),
                            Err(error) => Err(error),
                        }
                    }
                },
                Err(error) => Err(error.to_string()),
            })();
            let _ = out.send(Reply::SideAction(SideAnswer { chat_id, key, request, result }));
        });
    }
    #[cfg(test)]
    pub(crate) fn take_operations_for_test(&mut self, reply: Reply) {
        self.handle_operation(reply);
    }
    pub(crate) fn take_operations(&mut self, tx: &mut rune::Tx) {
        loop {
            let reply = match self.ops.rx.try_recv() { Ok(reply) => reply, Err(_) => break };
            self.handle_operation(reply);
        }
        if self.handoff.busy { crate::wake_again(tx, std::time::Duration::from_millis(100)); }
        if self.timeline.restore.hold_at.is_some() { tx.wake_after(std::time::Duration::from_millis(16)); self.tick_restore_hold(); }
    }
    fn handle_operation(&mut self, reply: Reply) {
        match reply {
            Reply::SideAction(answer) => {
                if self.side.session.as_ref().map(|session| session.chat_id.as_ref()) != Some(answer.chat_id.as_str()) {
                    // Sent, then another chat was put beside: the words kept for it are no longer unsent.
                    if let (Ok(()), SideRequest::Send(sent, _)) = (&answer.result, &answer.request) && self.side.drafts.get(&answer.key).is_some_and(|draft| draft.text.trim() == sent) { self.side.drafts.remove(&answer.key); }
                    return;
                }
                match answer.result {
                    Ok(_) => {
                        if let SideRequest::Send(text, _) = answer.request {
                            if self.side.draft.text.trim() == text { self.side.draft = rune::TextEdit::new(""); }
                        }
                    }
                    Err(error) => self.side.error = Some(error),
                }
            }
            Reply::SideAsked { serial, sent, session } => {
                // The pane may have been given to another chat meanwhile; the question is answered all the same.
                let shown = self.ops.expected[Destination::Side as usize] == serial;
                let waited = self.side_question.asked == serial;
                if waited { self.side_question.busy = false; }
                if shown { self.side.opening = None; }
                match session {
                    Ok(session) => {
                        if waited {
                            self.side_question.open = false;
                            self.side_question.turn = None;
                            self.side_question.text = rune::TextEdit::new("");
                        }
                        if shown {
                            self.side.adopt(session);
                            self.side_asked();
                        }
                    }
                    Err(error) => {
                        if shown && self.side.session.is_none() { crate::side_ui::shut(self); }
                        match sent {
                            // The form has no place for an attachment, and is no longer this chat's once the pane moved on.
                            Some((chat, sent)) if !(shown && waited && sent.images.is_empty() && sent.pastes.is_empty()) => {
                                let kept = crate::lanes::give_back(self, &chat, sent);
                                self.toasts.push("side-failed", &format!("Could not ask: {error}{kept}"), crate::toasts::Kind::Danger, self.now);
                            }
                            // The words come back with the reason, a `/btw` typed in the composer too.
                            _ if waited && (shown || self.side_question.open) => {
                                self.side_question.open = true;
                                self.side_question.error = Some(error);
                            }
                            _ => {}
                        }
                    }
                }
            }
            Reply::SideGone { id, result } => self.side_gone(&id, result),
            Reply::SideForm(reply) => crate::side_ui::landed(self, reply),
            Reply::CompareModels { seq, harness, result } => crate::compare_ui::landed(self, seq, &harness, result),
            Reply::WorkerPlan(reply) => crate::worker_plan_ui::apply(self, reply),
            Reply::Listing(overview) => self.apply_listing(&overview),
            Reply::RowOpen { serial, row_id, opened } => {
                if self.ops.expected[Destination::Main as usize] != serial { return; }
                self.finish_row_open(&row_id, opened);
            }
            Reply::Open { destination, serial, source, session } => {
                if self.ops.expected[destination as usize] != serial { return; }
                match (destination, session) {
                    (Destination::Main, Ok((session, page))) => {
                        if self.session.as_ref().is_some_and(|x| x.chat_id != source) { return; }
                        self.handoff.busy = false;
                        self.handoff.open = false;
                        self.draft = rune::TextEdit::new("");
                        self.keep_page(page);
                        self.adopt_native_session(session);
                    }
                    (Destination::Main, Err(error)) => {
                        self.handoff.busy = false;
                        if !self.handoff.open {
                        self.toasts.push("handoff-failed", &error, crate::toasts::Kind::Danger, self.now);
                    } else {
                        self.handoff.error = Some(error);
                    }
                    }
                    (Destination::Side, result) => {
                        crate::side_ui::opened(self, result);
                    }
                }
            }
            Reply::Targets { source, own, bootstrap } => {
                if self.session.as_ref().is_none_or(|s| s.chat_id != source) { return; }
                match bootstrap {
                    Ok(boot) => {
                        self.harnesses = boot.harnesses;
                        self.handoff.choosing_target = true;
                        self.handoff.error = if self.harnesses.iter().any(|h| h.available && h.id != own) { None } else { Some("No other harness is available here.".into()) };
                    }
                    Err(e) => self.handoff.error = Some(e),
                }
            }
            Reply::Handoff { source, target, bootstrap, models, limits } => {
                if self.session.as_ref().is_none_or(|s| s.chat_id != source) { return; }
                let Ok(boot) = bootstrap else { return };
                self.harnesses = boot.harnesses.clone();
                self.handoff.choosing_target = false;
                self.handoff.open = true;
                self.handoff.error = None;
                self.handoff.written = self.prefs.flag("handoffWrite");
                self.handoff.target = Some(target.clone());
                self.handoff.how = awui_view::handoff::how_for(&serde_json::to_value(&target).unwrap_or_default()).into();
                self.handoff.limits = limits.unwrap_or_default();
                let harnesses = serde_json::to_value(&self.harnesses).unwrap_or_default().as_array().cloned().unwrap_or_default();
                let Some(chat) = self.session.as_ref().map(|s| s.value.clone()) else { return };
                self.handoff.source = awui_view::handoff::handoff_source(&chat, &harnesses);
                self.handoff.linked = self.handoff.own();
                self.handoff.computer = None;
                self.handoff.computers.clear();
                self.handoff.computers_read = false;
                self.handoff_catalog_read_for = None;
                self.read_continue_computers();
                self.handoff.models = models.ok().and_then(|value| serde_json::from_value(value["models"].clone()).ok()).unwrap_or_default();
                let limited = awui_view::handoff::limited_harness_names(&self.handoff.limits);
                if let awui_view::handoff::WriterPlan::Writer { writer_name, note, .. } = awui_view::handoff::plan_writer(&self.handoff.source, &self.handoff.limits, &target.id, &target.display_name, None, limited.iter().any(|name| name == &target.display_name), &harnesses, true) {
                    self.handoff.writer_note = Some(note.map_or(writer_name, |note| note));
                }
            }
            Reply::ContinueComputers { source, result } => {
                if self.session.as_ref().is_none_or(|s| s.chat_id != source) { return; }
                match result {
                    Ok(answer) => {
                        self.handoff.computers = answer.computers;
                        self.handoff.computers_read = true;
                        // Its catalogue is asked for only once a linked computer is the choice.
                        if self.handoff.linked { self.open_continue_destinations(); }
                    }
                    // A server without linked computers offers none; the handoff on this computer still works.
                    Err(_) => self.handoff.computers_read = true,
                }
            }
            Reply::ContinueCatalog { source, computer, result } => {
                if self.session.as_ref().is_none_or(|s| s.chat_id != source) { return; }
                if self.handoff.computer.as_deref() != Some(computer.as_str()) { return; }
                match result {
                    Ok(catalog) => {
                        self.handoff.remote_harnesses = Some(catalog.harnesses.into_iter().filter(|h| h.available).map(|h| h.id).collect());
                        if let Some(first) = catalog.folders.first() { self.handoff.target_repo = rune::TextEdit::new(&first.path); }
                        self.handoff.remote_folders = catalog.folders;
                    }
                    Err(error) => self.handoff.error = Some(error),
                }
            }
            Reply::Continued { source, result, .. } => {
                if self.session.as_ref().is_none_or(|s| s.chat_id != source) { return; }
                self.handoff.busy = false;
                match result {
                    Ok(opened) => {
                        self.handoff.open = false;
                        self.handoff.linked = false;
                        self.handoff.computer = None;
                        self.handoff.computers.clear();
                        self.handoff.computers_read = false;
                        self.handoff_catalog_read_for = None;
                        self.handoff.target_repo = rune::TextEdit::new("");
                        match opened {
                            Ok((session, page)) => {
                                self.capture_tab_session();
                                self.draft = rune::TextEdit::new("");
                                self.keep_page(page);
                                self.adopt_native_session(session);
                                self.open_row = self.rows.iter().position(|row| row.id == self.tab_lifecycle.current_id().unwrap_or_default());
                                self.refresh_listing();
                            }
                            Err(error) => self.toasts.push("continue-open-failed", &error, crate::toasts::Kind::Danger, self.now),
                        }
                    }
                    Err(error) => self.toasts.push("continue-failed", &error, crate::toasts::Kind::Danger, self.now),
                }
            }
            Reply::BroughtBack { source, result } => {
                if self.session.as_ref().is_none_or(|s| s.chat_id != source) { return; }
                self.bring_back_busy = false;
                match result {
                    Ok(back) => self.toasts.push("brought-back", &awui_view::handoff::brought_back_text(&back.ref_, back.size), crate::toasts::Kind::Ok, self.now),
                    Err(error) => self.toasts.push("bring-back-failed", &error, crate::toasts::Kind::Danger, self.now),
                }
            }
            Reply::Points { chat_id, result } => {
                if self.timeline.chat_id != chat_id { return; }
                match result { Ok(points) => {
                    self.timeline.from = points["points"].as_array().and_then(|list| list.first()).and_then(|point| point["turn"].as_u64()).map(awui_view::side::End::Turn);
                    self.timeline.points = Some(points);
                    if let Some(end) = self.timeline.from.clone() { self.pick_timeline_end(end); }
                }, Err(error) => self.timeline.error = Some(error) }
            }
            Reply::Compare { chat_id, preview, from, to, result } => {
                if self.timeline.chat_id != chat_id { return; }
                if preview && self.timeline.restore.turn == Some(from) {
                    match result { Ok(value) => { self.timeline.restore.preview = Some(value); self.timeline.restore.error = None; } Err(e) => self.timeline.restore.error = Some(e) }
                } else if !preview && self.timeline.matches_comparison(&End::Turn(from), &to) {
                    match result { Ok(value) => self.timeline.comparison = Some(value), Err(e) => self.timeline.error = Some(e) }
                }
            }
            Reply::Restore { result, fork } => {
                self.timeline.restore.busy = false;
                match (result, fork) {
                    (Ok(value), Ok(fork)) => {
                        if let Some(receipt) = awui_view::side::restore_receipt(&value) {
                            self.timeline.restore.undo = Some((receipt.tree, receipt.paths.clone()));
                            let n = receipt.paths.len();
                            self.timeline.restore.receipt = Some(format!("Undid changes to {n} {}from turn {} on{}.", if n == 1 { "file " } else { "files " }, self.timeline.restore.turn.unwrap_or(1), if fork.is_some() { ", and forked the chat before it" } else { ". The agent was not told" }));
                        }
                        self.timeline.restore.turn = None;
                        if let Some(fork) = fork { self.open_work_chat(&fork.chat_id); }
                    }
                    (Ok(value), Err(error)) => {
                        self.timeline.restore.receipt = Some(format!("The file changes were restored, but the conversation could not be forked: {error}"));
                        self.timeline.restore.turn = None;
                        self.timeline.restore.error = None;
                        if let Some(receipt) = awui_view::side::restore_receipt(&value) {
                            self.timeline.restore.undo = Some((receipt.tree, receipt.paths));
                        }
                    }
                    (Err(error), _) => self.timeline.restore.error = Some(error),
                }
            }
            Reply::Opinions { chat_id, result } => {
                if self.opinions_chat.as_deref() == Some(chat_id.as_str()) {
                    self.opinions_fetching = false;
                    match result {
                        Ok(list) => {
                            self.opinions = list;
                            self.opinions_version = self.opinions_version.wrapping_add(1);
                            self.opinions_seen_at = f64::INFINITY;
                        }
                        Err(_) => self.opinions_seen_at = self.now,
                    }
                }
            }
            Reply::OpinionAsk(result) => match result {
                Ok(asked) => {
                    let chat_id = asked.opinion.chat_id.clone();
                    self.opinions.retain(|opinion| opinion.id != asked.opinion.id);
                    self.opinions.insert(0, asked.opinion);
                    self.opinions_version = self.opinions_version.wrapping_add(1);
                    self.opinion_ask = None;
                    self.open_side_chat(&chat_id);
                }
                Err(error) => {
                    if let Some(ask) = &mut self.opinion_ask {
                        ask.busy = false;
                        ask.error = Some(error);
                    }
                }
            },
            Reply::Fork(result) => match result {
                Ok(snapshot) => self.open_work_chat(&snapshot.chat_id),
                Err(error) => {
                    let now = self.now;
                    self.toasts.push("fork-failed", &format!("Could not fork from here: {error}"), crate::toasts::Kind::Danger, now);
                }
            },
            Reply::PutBack(result) => {
                self.timeline.restore.busy = false;
                match result { Ok(_) => { self.timeline.restore.undo = None; self.timeline.restore.receipt = Some("Your working tree is restored.".into()); }, Err(e) => self.timeline.restore.error = Some(e) }
            }
            Reply::Handover { handed, result, pick } => {
                if self.handover.pick.as_ref() != Some(&pick) { return; }
                match result {
                Ok(done) => {
                    self.handover.command = Some(done.command);
                    self.handover.held = handed && !done.live;
                    if handed && !done.live && pick.live_chat_id.as_ref().map(std::string::String::as_str) == self.session.as_ref().map(|session| session.chat_id.as_ref()) {
                        self.session = None;

                        self.open_row = None;
                        self.ops.bump(Destination::Side);
                        self.side.close();
                    }
                }
                Err(e) => self.handover.error = Some(e),
            }
            },
            Reply::Reclaim(result) => {
                self.handover.busy = false;
                match result {
                    Ok(session) => { self.handover.pick = None; self.session = Some(session); self.apply_session(); }
                    Err(e) => self.handover.error = Some(e),
                }
            },
            Reply::Stop(result) => match result {
            Ok(_) => self.handoff.error = Some("Stopping the summary writer. If a chat was not made, this source chat remains unchanged.".into()),
            Err(error) => {
                if error.to_string().contains("no_handoff_writer") { self.handoff.late = true; }
                self.handoff.error = Some(error.to_string());
            }
        },
        }
    }

    fn new_open(&mut self, where_: Destination) -> Option<(String, u64, String)> {
        self.ops.bump(where_);
        let source = if where_ == Destination::Main { self.session.as_ref().map(|s| s.chat_id.clone()).unwrap_or_default() } else { String::new() };
        Some((self.base.clone()?, self.ops.expected[where_ as usize], source))
    }

    pub(super) fn open_file_timeline(&mut self, side: bool) {
        self.timeline = timeline_ui::Timeline { open: true, side, ..Default::default() };
        let Some(base) = self.base.clone() else { return };
        let Some(chat_id) = (if side { self.side.session.as_ref() } else { self.session.as_ref() }).map(|session| session.chat_id.clone()) else { return };
        self.timeline.chat_id = chat_id.clone();
        self.ops.spawn(move |out| {
            let result = awui_client::Client::new(&base).map_err(|e| e.to_string()).and_then(|client| client.checkpoint_points(&chat_id).map_err(|e| e.to_string()));
            let _ = out.send(Reply::Points { chat_id, result });
        });
    }

    pub(crate) fn pick_timeline_end(&mut self, end: awui_view::side::End) {
        let (from, to) = self.timeline.choose(end);
        let Some(base) = self.base.clone() else { return };
        let Some(chat_id) = (if self.timeline.side { self.side.session.as_ref() } else { self.session.as_ref() }).map(|x| x.chat_id.clone()) else { return };
        let q_to = endpoint(&to);
        self.ops.spawn(move |out| {
            let result = awui_client::Client::new(&base).map_err(|e| e.to_string()).and_then(|client| client.checkpoint_compare(&chat_id, &from.to_string(), &q_to).map_err(|e| e.to_string()));
            let _ = out.send(Reply::Compare { chat_id, preview: false, from, to, result });
        });
    }

    pub(crate) fn open_restore(&mut self) {
        let Some(awui_view::side::End::Turn(turn)) = self.timeline.from.clone() else { return };
        self.open_restore_for(turn);
    }

    pub(crate) fn open_restore_for(&mut self, turn: u64) {
        if self.session.is_none() { return; }
        self.timeline.restore.turn = Some(turn);
        self.timeline.restore.preview = None;
        self.timeline.restore.skipped.clear();
        self.timeline.restore.hold_at = None;
        let Some(session) = &self.session else { return };
        let base = session.base.clone();
        let chat_id = session.chat_id.clone();
        self.timeline.chat_id = chat_id.clone();
        self.ops.spawn(move |out| {
            let result = awui_client::Client::new(&base).map_err(|e| e.to_string()).and_then(|client| client.checkpoint_preview(&chat_id, turn).map_err(|e| e.to_string()));
            let _ = out.send(Reply::Compare { chat_id, preview: true, from: turn, to: awui_view::side::End::Now, result });
        });
    }

    /// Fork the turn's own chat through this turn (`Fork from here`): the fork includes the
    /// answer it was asked from, and opens as its own chat when the server answers.
    pub(crate) fn fork_turn(&mut self, side: bool, through: u64) {
        let Some(session) = (if side { self.side.session.as_ref() } else { self.session.as_ref() }) else { return };
        let base = session.base.clone();
        let id = session.chat_id.clone();
        self.ops.spawn(move |out| {
            let result = awui_client::Client::new(&base).map_err(|e| e.to_string()).and_then(|client| client.fork_chat(&id, through).map_err(|e| e.to_string()));
            let _ = out.send(Reply::Fork(result));
        });
    }

    /// Note a newly applied chat for its second opinions (the web loads them with the chat):
    /// the last chat's cards clear at once, and the read itself waits for the settle below.
    pub(crate) fn load_opinions_if_new_chat(&mut self) {
        // A recorded fixture session is not a live chat: no background read fires for it, exactly
        // as its dead stream feeds nothing.
        let Some(session) = &self.session else { return };
        if session.is_recorded() { return; }
        let chat = session.chat_id.clone();
        if self.opinions_chat.as_deref() == Some(chat.as_str()) { return; }
        self.opinions_chat = Some(chat);
        self.opinions.clear();
        self.opinions_version = self.opinions_version.wrapping_add(1);
        self.opinions_seen_at = self.now;
        self.opinions_fetching = false;
    }

    /// Read the noted chat's second opinions once it has settled (half a second applied): the
    /// snapshot's own requests land first, and a failed read waits the same span before a retry.
    pub(crate) fn maybe_load_opinions(&mut self) {
        if self.opinions_fetching || self.now - self.opinions_seen_at < 0.5 { return; }
        let Some(session) = &self.session else { return };
        if session.is_recorded() || self.opinions_chat.as_deref() != Some(session.chat_id.as_str()) { return; }
        let base = session.base.clone();
        let chat = session.chat_id.clone();
        self.opinions_fetching = true;
        self.ops.spawn(move |out| {
            let result = awui_client::Client::new(&base).map_err(|e| e.to_string()).and_then(|client| client.second_opinions(&chat).map_err(|e| e.to_string()));
            let _ = out.send(Reply::Opinions { chat_id: chat, result });
        });
    }

    pub(crate) fn put_back(&mut self) {
        let Some((tree, paths)) = self.timeline.restore.undo.clone() else { return };
        let Some(session) = &self.session else { return };
        let base = session.base.clone(); let id = session.chat_id.clone();
        self.timeline.restore.busy = true;
        self.ops.spawn(move |out| {
            let result = awui_client::Client::new(&base).map_err(|e| e.to_string()).and_then(|client| client.checkpoint_put_back(&id, &tree, &paths).map_err(|e| e.to_string()));
            let _ = out.send(Reply::PutBack(result));
        });
    }

    fn tick_restore_hold(&mut self) {
        let Some(at) = self.timeline.restore.hold_at.take() else { return };
        if self.now - at < 0.6 { self.timeline.restore.hold_at = Some(at); return; }
        let paths = self.timeline.restore.paths();
        if paths.is_empty() || self.timeline.restore.preview.is_none() { return; }
        let Some(turn) = self.timeline.restore.turn else { return };
        let Some(session) = &self.session else { return };
        let fork = self.timeline.restore.fork && turn > 1;
        let base = session.base.clone(); let id = session.chat_id.clone();
        self.timeline.restore.busy = true;
        self.ops.spawn(move |out| {
            let Some(client) = awui_client::Client::new(&base).ok() else { return };
            let result = client.checkpoint_restore(&id, turn, &paths).map_err(|e| e.to_string());
            let fork = if fork && result.is_ok() {
                client.fork_chat(&id, turn - 1).map(Some).map_err(|error| error.to_string())
            } else {
                Ok(None)
            };
            let _ = out.send(Reply::Restore { result, fork });
        });
    }

    pub(crate) fn open_handover(&mut self, row: &str) {
        let Some(pick) = self.sessions.sessions.iter().find(|x| x.id == row && x.handover.unwrap_or(false)).cloned() else { return };
        self.handover.pick = Some(pick.clone());
        let Some(base) = self.base.clone() else { return };
        self.ops.spawn(move |out| {
            let result = awui_client::Client::new(&base).map_err(|e| e.to_string()).and_then(|client| client.resume_command(&pick.harness_id, &pick.workspace_id, &pick.id).map_err(|e| e.to_string()));
            let _ = out.send(Reply::Handover { handed: false, result, pick });
        });
    }
    pub(crate) fn open_handoff_menu(&mut self) {
        let Some(session) = self.session.as_ref() else { return };
        if session.value["sessionId"].is_null() { return; }
        let source = session.chat_id.clone();
        let own = session.value["harnessId"].as_str().unwrap_or("").to_string();
        if self.harnesses.is_empty() {
            let base = session.base.clone();
            self.ops.spawn(move |out| {
                let bootstrap = awui_client::Client::new(&base).map_err(|e| e.to_string()).and_then(|client| client.bootstrap().map_err(|e| e.to_string()));
                let _ = out.send(Reply::Targets { source, own, bootstrap });
            });
        } else {
            self.handoff.choosing_target = true;
        }
    }

    pub(crate) fn hand_to_terminal(&mut self) {
        let Some(session) = self.session.as_ref() else { return };
        let base = session.base.clone();
        let harness = session.value["harnessId"].as_str().unwrap_or_default().to_string();
        let workspace = session.workspace_id();
        let native = session.value["sessionId"].as_str().unwrap_or_default().to_string();
        if harness.is_empty() || workspace.is_empty() || native.is_empty() { return; }
        let pick = awui_view::session_groups::ProjectSession { title: session.value["title"].as_str().unwrap_or("").into(), id: native, harness_id: harness, workspace_id: workspace, live_chat_id: Some(session.chat_id.clone()), ..Default::default() };
        self.handover.pick = Some(pick.clone());
        self.handover.command = None;
        self.ops.spawn(move |out| {
            let result = awui_client::Client::new(&base).map_err(|e| e.to_string()).and_then(|client| client.session_handover(&pick.harness_id, &pick.workspace_id, &pick.id).map_err(|e| e.to_string()));
            let _ = out.send(Reply::Handover { handed: true, result, pick });
        });
    }
    pub(crate) fn reclaim_session(&mut self) {
        if !self.handover.held { return; }
        let Some(pick) = self.handover.pick.clone() else { return };
        let Some(base) = self.base.clone() else { return };
        self.handover.busy = true;
        self.ops.spawn(move |out| {
            let Some(client) = awui_client::Client::new(&base).ok() else { return };
            let result = client.session_reclaim(&pick.harness_id, &pick.workspace_id, &pick.id).map_err(|e| e.to_string()).and_then(|_| session::Session::resume(&base, &pick.harness_id, &pick.workspace_id, &pick.id));
            let _ = out.send(Reply::Reclaim(result));
        });
    }
}

fn failure_value(error: awui_api::ApiError) -> Value {
    match error {
        awui_api::ApiError::Http { status, code, message } => json!({"status":status,"code":code,"message":message}),
        error => json!({"status":0,"code":"network","message":error.to_string()}),
    }
}
pub fn endpoint(end: &End) -> String { match end { End::Turn(n) => n.to_string(), End::Now => "now".into() } }
pub fn options(how: &str, model: Option<&str>, written: bool) -> Value {
    let mut value = json!({"how":how});
    if let Some(model) = model { value["model"] = json!(model); }
    if written && how == "summary" { value["writer"] = json!({}); }
    value
}


#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn open_identity_is_not_a_http_error() {
        let mut operations = Operations::default();
        operations.bump(Destination::Side);
        assert_eq!(operations.expected[Destination::Side as usize], 3);
    }
    #[test]
    fn endpoint_and_writer_options_match_protocol() {
        assert_eq!(endpoint(&End::Now), "now");
        assert_eq!(endpoint(&End::Turn(3)), "3");
        assert_eq!(options("summary", Some("x/y"), true), json!({"how":"summary","model":"x/y","writer":{}}));
        assert_eq!(Destination::Side as usize, 1);
    }
}
