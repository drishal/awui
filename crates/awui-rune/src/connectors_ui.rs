//! Read-only MCP inventory shown in Settings → Connectors.
//! The authenticated server filters arguments, environment values and headers before this module
//! ever sees an entry. No connector, credential file or child process is started to draw this page.
use crate::settings_ui;
use crate::theme::{self, Theme};
use awui_view::mcp_inventory::{McpInventory, McpInventoryGroup, McpServerEntry};
use rune::{El, col, row, text};

/// The settings row's own height (`settings_ui::ROW_H` is private to that module).
const ROW_H: f32 = 64.0;

/// One connector row inside its harness's card: name and detail at the start, the status label
/// at the end, on the settings rows' own tokens (64 pt height, 16/10 padding, label size) and a
/// hairline under all but the last. Thin layout over `settings_ui::card`; the functional row
/// stays in `settings_ui`.
fn connector_row(t: &Theme, key: String, label: String, hint: String, status: String, last: bool) -> El {
    let line = row().w_full().min_h(ROW_H).px(16.0).py(10.0).gap(16.0).center_y()
        .child(settings_ui::row_text(t, &label, &hint).grow(1.0).min_w(0.0));
    // An unflagged connector has no label with no words leaving an artificial blank gap.
    let line = if status.is_empty() { line } else { line.child(text(status).font(theme::small()).color(t.muted)) };
    settings_ui::ruled(t, key, line, last)
}

/// A note has descriptive text only, in the same inset as the other rows.
fn connector_note(t: &Theme, key: String, word: &str) -> El {
    col().key(key).w_full().px(16.0).py(10.0).child(settings_ui::row_text(t, "", word))
}

/// The status words for one server's entry: its transport and target, plus which flags apply.
fn server_detail(server: &McpServerEntry) -> (String, String) {
    let detail = match (server.transport.as_str(), server.target.as_str()) {
        ("http", "") => "HTTP endpoint".into(),
        ("stdio", "") => "stdio".into(),
        ("unknown", "") => "No command or URL in its entry".into(),
        ("unknown", _) => "transport not stated".into(),
        ("http", target) => format!("HTTP · {target}"),
        (transport, "") => format!("{transport} · no target given"),
        ("stdio", target) => format!("stdio · {target}"),
        (transport, target) => format!("{transport} · {target}"),
    };
    let mut flags: Vec<&str> = Vec::new();
    if server.disabled { flags.push("off"); }
    if server.awui_own { flags.push("awui's own"); }
    (detail, flags.join(" · "))
}

fn server_row(t: &Theme, group_id: &str, index: usize, server: &McpServerEntry, last: bool) -> El {
    let (detail, status) = server_detail(server);
    connector_row(t, format!("connector-{group_id}-{index}"), server.name.clone(), detail, status, last)
}

fn group_card(t: &Theme, group: &McpInventoryGroup, awui: bool) -> El {
    let key = group.harness_id.clone();
    let servers = group.servers.len();
    let count = match servers { 1 => "1 server".to_string(), n => format!("{n} servers") };
    let status = if awui || group.installed { count } else { "not installed".to_string() };
    let hint = group.source.clone().unwrap_or_else(|| if awui { "its isolated agent folder".into() } else { "awui cannot read this harness's MCP setup".into() });
    let name = if awui { "Awui harness".to_string() } else { group.display_name.clone() };
    let mut rows = vec![connector_row(t, format!("connector-{key}"), name, hint, status, servers == 0 && group.note.is_none())];
    rows.extend(group.servers.iter().enumerate().map(|(index, server)| {
        server_row(t, &group.harness_id, index, server, index + 1 == servers && group.note.is_none())
    }));
    if let Some(note) = &group.note {
        rows.push(connector_note(t, format!("connector-note-{key}"), note));
    }
    settings_ui::card(t, rows)
}

/// The clearly marked offline sample, used only when no server is running (or an older one has
/// no inventory route). It states its own scope; no live inventory or credential is invented here.
fn sample() -> McpInventory {
    serde_json::from_value(serde_json::json!({
        "scope": "read-only sample; no live harnesses probed",
        "awui": {"harnessId": "awui", "displayName": "Awui", "installed": true, "source": null, "note": null,
            "servers": [{"name": "delegation", "transport": "stdio", "target": "awui orchestrator", "disabled": false, "awuiOwn": true}]},
        "groups": [{"harnessId": "pi", "displayName": "Pi", "installed": true, "source": null,
            "note": "arguments and environment values stay server-side",
            "servers": [{"name": "review-tools", "transport": "http", "target": "127.0.0.1:4783", "disabled": false, "awuiOwn": false}]}]
    })).expect("explicit offline sample connector shape")
}

pub fn section(s: &crate::State) -> El {
    let t = &s.theme;
    let mut body = col().key("settings-connectors").w_full().max_w(880.0).gap(14.0)
        .child(text("Connectors").font(theme::section_heading()).color(t.text))
        .child(text("The MCP servers each harness is configured to reach, read from the server's inventory. Read-only: awui starts no server and shows no argument, environment value, or header.").font(theme::small()).color(t.muted).wrap());
    match s.settings.mcp.as_ref() {
        None if s.settings.mcp_error.is_some() => {
            body = body.child(text(s.settings.mcp_error.clone().unwrap_or_default()).font(theme::small()).color(t.danger).wrap());
        }
        None => body = body.child(text("Reading…").font(theme::small()).color(t.muted)),
        Some(inventory) => {
            if inventory.scope.starts_with("read-only sample") {
                body = body.child(text("Offline sample only. With a live server, these entries come from its read-only inventory route.").font(theme::label()).color(t.muted).wrap());
            }
            body = body.child(text(inventory.scope.clone()).font(theme::small()).color(t.muted).wrap())
                .child(group_card(t, &inventory.awui, true))
                .child(text("A bot's own chat reaches only this isolated Awui agent folder, not the user-level tools of another harness. The render and delegation extensions are not MCP servers.").font(theme::small()).color(t.muted).wrap())
                .children(inventory.groups.iter().map(|group| group_card(t, group, false)));
        }
    }
    body
}

/// The explicit no-server stand-in the parent's update path applies for `McpRead::Unsupported`.
pub fn offline_sample(s: &mut crate::State) { s.settings.mcp = Some(sample()); }

#[cfg(test)]
mod tests {
    use super::*;

    // The drawing tests live in settings_ui.rs; this checks the sample's shape and flags only.
    #[test]
    fn offline_sample_decodes_with_its_flags_intact() {
        let sample = sample();
        assert!(sample.scope.starts_with("read-only sample"));
        assert_eq!(sample.awui.servers[0].name, "delegation");
        assert!(sample.awui.servers[0].awui_own);
        assert!(!sample.awui.servers[0].disabled);
        assert_eq!(sample.groups[0].servers[0].transport, "http");
        assert!(!sample.groups[0].servers[0].awui_own);
        let (detail, status) = server_detail(&sample.groups[0].servers[0]);
        assert_eq!(detail, "HTTP · 127.0.0.1:4783");
        assert!(status.is_empty());
        let (detail, status) = server_detail(&sample.awui.servers[0]);
        assert_eq!(detail, "stdio · awui orchestrator");
        assert_eq!(status, "awui's own");
        let mut unknown = McpServerEntry { name: "blank".into(), transport: "unknown".into(), target: String::new(), disabled: true, awui_own: false };
        assert_eq!(server_detail(&unknown).0, "No command or URL in its entry");
        unknown.target = "configured but opaque".into();
        assert_eq!(server_detail(&unknown).0, "transport not stated");
        let named = McpServerEntry { name: "docs".into(), transport: "http".into(), target: String::new(), disabled: false, awui_own: false };
        assert_eq!(server_detail(&named).0, "HTTP endpoint");
    }
}
