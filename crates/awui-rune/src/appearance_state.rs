//! Accepted server appearance settings and the background reads behind them.
//! The draft remains a separate `SettingsDraft` until its Save is accepted.
#[derive(Debug, Default)]
pub struct Appearance {
    pub theme: Option<awui_client::ThemeChoice>,
    /// The committed library pick (`theme_scheme`); `None` is theme.yml, meaningful only under `Base16`.
    pub theme_scheme: Option<String>,
    pub server_theme: awui_client::ServerTheme,
    /// The footer theme menu (`ThemeMenu.tsx`): open, its trigger's key, the pointed row, a live preview.
    pub theme_menu: bool,
    pub theme_menu_anchor: String,
    pub theme_menu_active: usize,
    pub theme_previewing: bool,
    pub theme_save_rx: Option<std::sync::mpsc::Receiver<Result<awui_client::ServerSettings, String>>>,
    /// The committed look before an optimistic menu pick, restored when its save is refused.
    pub theme_save_before: Option<(Option<awui_client::ThemeChoice>, Option<String>, awui_client::ServerTheme)>,
    pub theme_error: Option<String>,
    /// Scheme-library writes (Upload/Duplicate/Export/Delete): busy, refusal, and Delete's Undo record.
    pub theme_lib_busy: bool,
    pub theme_lib_error: Option<String>,
    pub theme_lib_removed: Option<(String, String, String)>,
    pub theme_lib_rx: Option<std::sync::mpsc::Receiver<Result<crate::theme_menu::LibReply, String>>>,
    /// The open base16 editor (New/Duplicate/Edit), with its own save worker's answer.
    pub theme_editor: Option<crate::theme_editor::Editor>,
    /// A press that needs the frame's `Tx` (the file dialogs), taken by the next poll.
    pub theme_upload_wanted: bool,
    pub theme_export_wanted: Option<(String, String)>,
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
