//! Bake the web bundle into the binary: `dist/web` as it stands at build time, so a
//! deployed binary serves the UI with no folder beside it. The folder is read only
//! when it exists; a release build without one carries nothing and serves the disk
//! folder when a checkout has it.
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

fn main() {
    let manifest =
        PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap_or_else(|_| ".".to_string()));
    let workspace = manifest
        .parent()
        .and_then(Path::parent)
        .map(Path::to_path_buf)
        .unwrap_or(manifest.clone());
    let web = workspace.join("dist").join("web");
    println!("cargo:rerun-if-changed={}", web.display());
    let out_dir = std::env::var("OUT_DIR").unwrap_or_else(|_| ".".to_string());
    let mut code =
        String::from("pub static EMBEDDED_WEB: &[awui_http::assets::EmbeddedFile] = &[\n");
    if web.join("index.html").is_file() {
        let mut files = Vec::new();
        walk(&web, "/", &mut files);
        files.sort();
        for (served, file) in files {
            let ext = Path::new(&served)
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("");
            // Source maps are huge and the binary has no debugger to read them.
            if ext.eq_ignore_ascii_case("map") {
                continue;
            }
            let content_type = content_type(ext);
            let _ = writeln!(
                code,
                "    awui_http::assets::EmbeddedFile {{ path: {served:?}, content_type: {content_type:?}, bytes: include_bytes!({file:?}) }},",
                served = served,
                content_type = content_type,
                file = file.to_string_lossy(),
            );
        }
    }
    code.push_str("];\n");
    let target = Path::new(&out_dir).join("web_embed.rs");
    std::fs::write(&target, code)
        .unwrap_or_else(|error| panic!("cannot write {}: {error}", target.display()));
    // The compiled terminal client, embedded only when AWUI_TUI_BINARY names one:
    // the packaging script builds `awui-tui` into the same target, then rebuilds
    // the whole workspace with AWUI_TUI_EMBED set, so this crate's dependency
    // awui-cli embeds the bytes (its own build.rs) and the packaged one-binary
    // carries its own client. A plain `cargo build` sets nothing and embeds
    // nothing — no unconditional heavy awui-tui compile on a server build.
    println!("cargo:rerun-if-env-changed=AWUI_TUI_BINARY");
    // Deployed embedded binaries still load the TypeScript extension files through `-e`.
    // A debug checkout resolves those directly; a compiled runtime can materialize this map.
    let extensions = ["rewind-to.ts","render-html.ts","orchestrate.ts","eval-python.ts","render-html-mcp.mjs","orchestrate-mcp.mjs"];
    let mut map = String::from("pub static EMBEDDED_EXTENSIONS: &[(&str, &[u8])] = &[\n");
    for name in extensions {
        let file = workspace.join("extensions").join(name);
        println!("cargo:rerun-if-changed={}",file.display());
        let _ = writeln!(map,"    ({name:?}, include_bytes!({path:?})),",path=file.to_string_lossy());
    }
    map.push_str("];\n");
    std::fs::write(Path::new(&out_dir).join("extensions_embed.rs"),map).unwrap_or_else(|error| panic!("cannot embed extensions: {error}"));
    // The bounded page driver is embedded in awui-http itself and materializes on first use;
    // touching the same path here refreshes the helper when its source changes.
    let helper = manifest.parent().unwrap_or(&manifest).join("awui-http/assets/render-browser.mjs");
    println!("cargo:rerun-if-changed={}", helper.display());
    println!("cargo:rerun-if-changed=build.rs");
    // The awui release version: the repository's package.json, so the binary and the
    // server it replaces report the same number.
    println!(
        "cargo:rerun-if-changed={}",
        workspace.join("package.json").display()
    );
    if let Ok(text) = std::fs::read_to_string(workspace.join("package.json"))
        && let Some(version) = package_version(&text)
    {
        println!("cargo:rustc-env=AWUI_VERSION={version}");
    }
}

/// `"version": "0.0.3"` from package.json, without a JSON dependency at build time.
fn package_version(text: &str) -> Option<String> {
    let at = text.find("\n  \"version\"")?;
    let rest = &text[at + "\"version\"".len()..];
    let colon = rest.find(':')?;
    let rest = rest[colon + 1..].trim_start();
    let rest = rest.strip_prefix('"')?;
    let end = rest.find('"')?;
    Some(rest[..end].to_string())
}

fn walk(dir: &Path, prefix: &str, out: &mut Vec<(String, PathBuf)>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if path.is_dir() {
            walk(&path, &format!("{prefix}{name}/"), out);
        } else {
            out.push((format!("{prefix}{name}"), path));
        }
    }
}

/// The types scripts/build-binary.ts's embedded map uses; an unknown extension is bytes.
fn content_type(ext: &str) -> &'static str {
    match ext.to_ascii_lowercase().as_str() {
        "html" => "text/html; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "woff2" => "font/woff2",
        "wasm" => "application/wasm",
        "webmanifest" => "application/manifest+json",
        _ => "application/octet-stream",
    }
}
