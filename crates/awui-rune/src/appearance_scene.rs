//! Offline scenes proving Appearance's real palette, geometry and tool choices.
use awui_client::{Density, SidebarStyle, ThemeChoice, ToolStyle};

use crate::State;

pub fn scene(s: &mut State, light: bool, base16: bool) {
    s.load_fixture("showcase");
    crate::scene_session_nav(s, "sidebar-filters");
    s.nav.filters_open = false;
    s.settings.open = true;
    s.settings.section = crate::settings_ui::section_at("look");
    s.settings.light = light;
    s.settings.draft = Some(crate::settings_ui::sample_draft());
    s.settings.reseed();
    s.session = Some(crate::session::Session::recorded("http://127.0.0.1:9", "appearance-fixture", serde_json::from_str(include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/chats/showcase.json"))).expect("recorded Appearance scene")));
    // A small real library: a read-only built-in (Ocean), two editable schemes (Nord, Solar Light),
    // and one file the server could not parse — the four card states the web's grid draws.
    let library = serde_json::json!({
        "themes":[
            {"id":"broken","name":"Broken scheme","polarity":"light","palette":{},"vars":{},"themeColor":null,"fonts":{},"readOnly":false,"problem":"Cannot parse this file"},
            {"id":"nord","name":"Nord","polarity":"dark","palette":{"base00":"#2e3440","base08":"#bf616a","base0D":"#81a1c1"},"vars":{"--bg":"#2e3440"},"themeColor":"#2e3440","fonts":{},"readOnly":false},
            {"id":"ocean","name":"Ocean","polarity":"dark","palette":{"base00":"#2b303b","base08":"#bf616a","base0D":"#8fa1b3"},"vars":{"--bg":"#2b303b"},"themeColor":"#2b303b","fonts":{},"readOnly":true},
            {"id":"solar","name":"Solar Light","polarity":"light","palette":{"base00":"#fdf6e3","base08":"#dc322f","base0D":"#268bd2"},"vars":{"--bg":"#fdf6e3"},"themeColor":"#fdf6e3","fonts":{},"readOnly":false}
        ],
        "selected":"ocean", "writable":true, "max":64
    });
    s.appearance.library = Some(serde_json::from_value(library).expect("scene theme library"));
    let theme = if base16 { Some(ThemeChoice::Base16) } else if light { Some(ThemeChoice::Light) } else { Some(ThemeChoice::Dark) };
    s.appearance.theme = theme.clone();
    s.appearance.sidebar_style = Some(SidebarStyle::Compact);
    s.appearance.tool_style = Some(ToolStyle::Lines);
    s.appearance.density = Some(Density::Compact);
    s.appearance.show_status_bar = true;
    s.appearance.server_version = "0.0.3".into();
    s.appearance.text_scale = 1.0;
    s.appearance.server_theme = if base16 {
        awui_client::ServerTheme {
            source:"library".into(), name:Some("Ocean".into()), polarity:Some("dark".into()),
            vars:[("bg","#2b303b"),("surface","#343d46"),("surface-2","#4f5b66"),("text","#eff1f5"),("text-2","#c0c5ce"),("muted-text","#a7adba"),("accent","#8fa1b3"),("accent-fg","#0f1115"),("warn","#ebcb8b"),("danger","#bf616a"),("ok","#a3be8c"),("info","#96b5b4"),("thinking","#b48ead"),("orange","#d08770")].into_iter().map(|(key,value)|(format!("--{key}"),value.into())).collect(),
            ..Default::default()
        }
    } else { Default::default() };
    s.theme = crate::appearance_ui::resolve_theme(theme.as_ref(), Some(&s.appearance.server_theme), light);
    s.kit = crate::kit_for(&s.theme);
    s.chat_kit = s.kit.with_text_scale(s.appearance.text_scale);
    crate::settings_ui::edit(s, |draft| {
        draft.values.theme = theme;
        draft.values.theme_scheme = if base16 { Some("ocean".into()) } else { None };
        draft.values.sidebar_style = Some(SidebarStyle::Compact);
        draft.values.tool_style = Some(ToolStyle::Lines);
        draft.values.density = Some(Density::Compact);
        draft.values.show_status_bar = true;
    });
    let accepted = s.settings.draft.as_ref().expect("scene draft").view().server;
    s.settings.draft.as_mut().expect("scene draft").saved(accepted, None);
    s.settings.reseed();
}
