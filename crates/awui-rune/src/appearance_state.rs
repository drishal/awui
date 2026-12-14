//! Accepted server appearance settings and the background reads behind them.
//! The draft remains a separate `SettingsDraft` until its Save is accepted.
#[derive(Debug, Default)]
pub struct Appearance {
    pub theme: Option<awui_client::ThemeChoice>,
    pub server_theme: awui_client::ServerTheme,
    pub library: Option<awui_client::ThemeList>,
    pub library_error: Option<String>,
    pub library_rx: Option<std::sync::mpsc::Receiver<Result<awui_client::ThemeList, String>>>,
    pub theme_select: rune_kit::SelectState,
    pub text_scale: f32,
    pub sidebar_style: Option<awui_client::SidebarStyle>,
    pub tool_style: Option<awui_client::ToolStyle>,
    pub density: Option<awui_client::Density>,
    pub show_status_bar: bool,
    pub server_version: String,
}
