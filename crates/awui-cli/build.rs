//! The `embedded-tui` feature's build: when the embedding crate (awui-serve)
//! names a compiled `awui-tui` through `AWUI_TUI_EMBED`, its bytes are written
//! into OUT_DIR once so the launcher's `include_bytes!` resolves. No feature, no
//! file: a plain build of this crate embeds nothing and compiles no client.
use std::path::{Path, PathBuf};

fn main() {
    println!("cargo:rerun-if-env-changed=AWUI_TUI_EMBED");
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap_or_else(|_| ".".to_string()));
    let target = out_dir.join("awui_tui_embed.rs");
    let named = std::env::var_os("AWUI_TUI_EMBED").map(PathBuf::from);
    if let Some(tui) = &named {
        // Watched even while it does not exist yet, so a client compiled later is baked into the next build.
        println!("cargo:rerun-if-changed={}", tui.display());
    }
    match named.filter(|path| path.is_file()) {
        Some(tui) => {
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
    embed_tern(&out_dir);
    // Keep the generated module's contract: include_bytes! over an absolute path.
    let _ = Path::new(&target).metadata();
}

/// The Tern client's one file, `dist/tern/awui-tern.mjs` (`npm run build` writes it), as the web bundle is baked in: the
/// file when the checkout has built it, else nothing, and `awui tern` says so.
fn embed_tern(out_dir: &Path) {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap_or_else(|_| ".".to_string()));
    let bundle = manifest.join("../../dist/tern/awui-tern.mjs");
    println!("cargo:rerun-if-changed={}", bundle.display());
    let code = if bundle.is_file() { format!("pub static CLIENT: &[u8] = include_bytes!({bundle:?});") } else { "pub static CLIENT: &[u8] = &[];".to_string() };
    let target = out_dir.join("awui_tern_embed.rs");
    std::fs::write(&target, code).unwrap_or_else(|error| panic!("cannot write {}: {error}", target.display()));
}
