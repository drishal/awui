//! The native side of a deferred resume. Its native transcript was read before the child started,
//! so the page does not wait behind an empty view. Operations preserve wire order: those that need
//! the live harness wait for the initial commands; simple reads answer from its settled state.
use std::sync::{Arc, Condvar, Mutex};
use serde_json::Value;
use crate::types::{HarnessEvent,LiveChat};
use crate::pi::PiChat;

pub(crate) type Ready = Arc<(Mutex<bool>,Condvar)>;

pub(crate) struct DeferredChat {
    chat: Arc<PiChat>,
    ready: Ready,
}

impl DeferredChat {
    pub(crate) fn new(chat: Arc<PiChat>, ready: Ready) -> Self { Self { chat,ready } }
    fn wait(&self) {
        let (lock,publish) = &*self.ready;
        if let Ok(mut ready) = lock.lock() {
            while !*ready {
                let Ok(next) = publish.wait(ready) else { return };
                ready = next;
            }
        }
    }
}

impl LiveChat for DeferredChat {
    fn native_id(&self) -> String { self.chat.native_id() }
    fn prompt(&self, text: String, source: Option<&'static str>) {
        self.wait();
        let restarting = self.chat.state_is_running();
        let result = self.chat.prompt_result(text.clone());
        if result.is_err() && restarting {
            // Resume may have picked up work of its own while the first prompt waited. Queue
            // that prompt behind it; no new root prompt is sent into the running native turn.
            if self.chat.follow_up(text) { return }
        }
        if let Err(error) = result {
            let _ = self.chat.events.send(HarnessEvent::Rejected { message:error.clone() });
            let _ = self.chat.events.send(HarnessEvent::Notice { level:crate::types::NoticeLevel::Error,text:error });
        }
        let _ = source;
    }
    fn stop(&self) { self.chat.stop(); }
    fn compact(&self, instructions: Option<&str>) -> bool { self.wait(); self.chat.compact(instructions) }
    fn steer(&self, text: String) -> bool { self.wait(); self.chat.steer(text) }
    fn follow_up(&self, text: String) -> bool { self.wait(); self.chat.follow_up(text) }
    fn replace_queue(&self, steering: &[String], follow_up: &[String]) -> bool { self.wait(); self.chat.replace_queue(steering,follow_up) }
    fn config(&self) -> Option<Value> { self.chat.config() }
    fn models(&self) -> Option<Value> { self.chat.models() }
    fn refresh_models(&self) -> bool { self.wait(); self.chat.refresh_models() }
    fn set_config(&self, patch: &Value) -> bool { self.wait(); self.chat.set_config(patch) }
    fn usage(&self) -> Option<Value> { self.ready.0.lock().ok().is_some_and(|ready| *ready).then(|| self.chat.usage()).flatten() }
    fn context(&self) -> Option<Value> { self.ready.0.lock().ok().is_some_and(|ready| *ready).then(|| self.chat.context()).flatten() }
    fn todos(&self) -> Vec<crate::types::TodoItem> { if *self.ready.0.lock().unwrap_or_else(|_| unreachable!()) { self.chat.todos() } else { Vec::new() } }
    fn commands(&self) -> Vec<Value> { self.wait(); self.chat.commands() }
    fn respond(&self, request_id: &str, answer: Value) { self.wait(); self.chat.respond(request_id,answer); }
    fn form_html(&self, request_id: &str) -> Option<String> { self.chat.form_html(request_id) }
    fn rename(&self, name: &str) -> bool { self.wait(); self.chat.rename(name) }
    fn rewind(&self, turn: u64, text: String) -> bool { self.wait(); self.chat.rewind(turn,text) }
    fn history(&self) -> Vec<Value> { self.wait(); self.chat.history() }
    fn raw_tool_names(&self) -> bool { self.chat.raw_tool_names() }
    fn dispose(&self) { self.chat.dispose(); }
}
