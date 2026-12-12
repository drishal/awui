//! Opt-in live probe for the native Codex adapter's `project_catalog` through the
//! real managed daemon socket. Skipped unless `AWUI_REAL_CODEX_PROBE=1` is set,
//! so the default `cargo test -p awui-harness` run stays offline and green.
//! Read-only: it only asks the daemon for model metadata and never touches the
//! user's auth or config files.

use std::error::Error;
use std::path::Path;
use std::time::Duration;

use awui_harness::codex::CodexAdapter;
use awui_harness::types::Adapter;

#[tokio::test(flavor = "current_thread")]
async fn reads_real_daemon_models_when_opted_in() -> Result<(), Box<dyn Error>> {
    if std::env::var_os("AWUI_REAL_CODEX_PROBE").is_none() {
        eprintln!("skipped: set AWUI_REAL_CODEX_PROBE=1 to run the live daemon probe");
        return Ok(());
    }

    let adapter = CodexAdapter::new();

    // Bounded so a stalled socket cannot hang the suite past the 20 s cap.
    let catalog = tokio::time::timeout(Duration::from_secs(20), async {
        adapter.project_catalog(Path::new("/tmp"))
    })
    .await
    .map_err(|_| "project_catalog timed out after 20s")?;

    let catalog = match catalog {
        Some(c) => c,
        None => return Err("project_catalog returned None: no managed daemon socket answered".into()),
    };

    let models = catalog
        .get("models")
        .and_then(|m| m.as_array())
        .ok_or("catalog missing a models array")?
        .clone();
    assert!(!models.is_empty(), "daemon reported no models");

    let default_model = catalog
        .get("default")
        .and_then(|d| d.get("model"))
        .and_then(|m| m.as_str())
        .map(str::to_owned)
        .unwrap_or_default();

    println!("daemon models = {}; default model = {}", models.len(), default_model);
    Ok(())
}
