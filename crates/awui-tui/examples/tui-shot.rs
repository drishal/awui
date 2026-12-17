//! Render a deterministic TUI frame fixture; the interactive executable lives in `src/main.rs`.
fn main() {
    if let Err(error) = awui_tui::shot::run_from_args(std::env::args().skip(1)) {
        eprintln!("tui-shot: {error}");
        std::process::exit(1);
    }
}
