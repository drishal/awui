//! The open chat's model catalogue (`session.value["config"]["models"]`) parsed to `ModelInfo`
//! once and reused by the three readers that each used to deserialise it from JSON on every
//! rebuild and every stream chunk: `read_config` (the model chip and menu lists), `chat_source`
//! (the model picker) and `file_only` (the composer's image note and chips).
//!
//! The raw JSON value is the cache key. A snapshot event (replaces `session.value`), a `config`
//! event (replaces `config`), or any in-place write to `config.models` (a scene, a test) makes
//! the next read see a different value and parse again; nothing else invalidates it.

use std::cell::RefCell;
use std::rc::Rc;

use awui_client::ModelInfo;

/// One chat catalogue's parsed models, keyed by the exact JSON it was parsed from.
#[derive(Default)]
pub(crate) struct ModelCatalogue {
    cached: RefCell<Option<(Option<serde_json::Value>, Rc<[ModelInfo]>)>>,
}

impl ModelCatalogue {
    /// The catalogue `raw` (`config.models`) names, parsed only when `raw` differs from the JSON
    /// the cache holds. `None` is an absent catalogue: an empty slice.
    pub(crate) fn models(&self, raw: Option<&serde_json::Value>) -> Rc<[ModelInfo]> {
        let mut slot = self.cached.borrow_mut();
        if let Some((cached, models)) = slot.as_ref()
            && cached.as_ref() == raw
        {
            return Rc::clone(models);
        }
        let models: Rc<[ModelInfo]> = match raw {
            Some(raw) => serde_json::from_value::<Vec<ModelInfo>>(raw.clone()).unwrap_or_default().into(),
            None => Rc::from([]),
        };
        *slot = Some((raw.cloned(), Rc::clone(&models)));
        models
    }

    /// The open chat's `config.models`; `None` (empty) when no chat or no config is open.
    pub(crate) fn chat(&self, s: &crate::State) -> Rc<[ModelInfo]> {
        let raw = s.session.as_ref().and_then(|session| session.value.get("config")).and_then(|config| config.get("models"));
        self.models(raw)
    }
}
