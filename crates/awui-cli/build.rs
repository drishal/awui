//! The `embedded-tui` feature's build: when the embedding crate (awui-serve)
//! names a compiled `awui-tui` through `AWUI_TUI_EMBED`, its bytes are written
//! into OUT_DIR once so the launcher's `include_bytes!` resolves. No feature, no
//! file: a plain build of this crate embeds nothing and compiles no client.
use std::path::{Path, PathBuf};

fn main() {
    println!("cargo:rerun-if-env-changed=AWUI_TUI_EMBED");
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap_or_else(|_| ".".to_string()));
    let target = out_dir.join("awui_tui_embed.rs");
    match std::env::var_os("AWUI_TUI_EMBED").map(PathBuf::from).filter(|path| path.is_file()) {
        Some(tui) => {
            println!("cargo:rerun-if-changed={}", tui.display());
            // The bytes stay beside this generated file in OUT_DIR; include_bytes!
            // resolves against the path written here, never copied into the source tree.
            std::fs::write(&target, format!("pub static TUI: &[u8] = include_bytes!({:?});", tui))
                .unwrap_or_else(|error| panic!("cannot write {}: {error}", target.display()));
        }
        None => {
            // The feature without a file: nothing to embed, the launcher's lookup
            // chain stands. Never an empty-with-bytes mismatch.
            std::fs::write(&target, "pub static TUI: &[u8] = &[];")
                .unwrap_or_else(|error| panic!("cannot write {}: {error}", target.display()));
        }
    }
    // Keep the generated module's contract: include_bytes! over an absolute path.
    let _ = Path::new(&target).metadata();
}
