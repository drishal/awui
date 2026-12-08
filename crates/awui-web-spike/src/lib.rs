//! S1 fixture-only browser entrypoint. Shared views keep their crate:: imports.
#![forbid(unsafe_code)]

pub use awui_web_spike_chat::{fold, model};

mod chat_ui;
mod composer_ui;
mod effort;
mod fixture;
mod menus_ui;
mod sidebar_ui;
mod feed;
mod icons;
mod theme;
mod toasts;
mod ui;

include!(concat!(env!("CARGO_MANIFEST_DIR"), "/src/state.rs"));

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen(module = "/browser.js")]
extern "C" {
    #[cfg(target_arch = "wasm32")]
#[wasm_bindgen(js_name = markReady)]
    fn mark_ready();
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen(start)]
pub fn start() {
    console_error_panic_hook::set_once();
    run_showcase();
}
