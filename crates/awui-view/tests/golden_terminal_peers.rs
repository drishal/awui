//! `src/web/terminal-peers.ts` against `awui_view::terminal_peers`.
mod common;
use awui_view::terminal_peers;
use common::check;
use serde_json::{json, Value};

#[test]
fn terminal_peers_answers_as_the_web_does() {
    check("terminal-peers", |fun, args| match fun {
        "peerTerminals" => Some(json!(terminal_peers::peer_terminals(args.first().unwrap_or(&Value::Null)))),
        "advertisesTermOpen" => Some(json!(terminal_peers::advertises_term_open(args.first().unwrap_or(&Value::Null)))),
        _ => None,
    });
}
