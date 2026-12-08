//! Peer terminals in the panel (`src/web/terminal-peers.ts`, ported): which configured peers a
//! "New terminal on…" menu may name. The answer comes from GET /api/mesh, whose peers rows carry what
//! peer.info advertises — the cap list that says whether the peer's own policy opens `term.open` at all.
//! The exact cap shape is the mesh server's, so the read is deliberately tolerant: a cap list spelled as a
//! flat array, as the info's allow/ask split, or as a name-to-decision map all count; anything else is not
//! a terminal peer. Pure, so the panel stays layout and this stays testable.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// One configured peer the panel can open a terminal on (`MeshPeerTarget`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MeshPeerTarget {
    pub name: String,
}

/// How a peer's capability list may spell "term.open is open here" (`advertisesTermOpen`).
pub fn advertises_term_open(caps: &Value) -> bool {
    if let Some(list) = caps.as_array() {
        return list.iter().any(|cap| cap.as_str() == Some("term.open"));
    }
    if let Some(record) = caps.as_object() {
        let lists: Vec<&Value> = ["allow", "ask"].iter().filter_map(|key| record.get(*key)).filter(|value| value.is_array()).collect();
        if !lists.is_empty() {
            return lists.iter().any(|list| list.as_array().unwrap().iter().any(|cap| cap.as_str() == Some("term.open")));
        }
        // A name-to-decision map: term.open present with any decision short of deny.
        let decision = record.get("term.open");
        return decision.and_then(Value::as_str).is_some_and(|decision| decision != "deny");
    }
    false
}

/// The configured peers this panel's "New terminal on…" menu can offer, in the order the server listed them (`peerTerminals`).
pub fn peer_terminals(payload: &Value) -> Vec<MeshPeerTarget> {
    let Some(peers) = payload.get("peers").and_then(Value::as_array) else { return Vec::new() };
    let mut targets: Vec<MeshPeerTarget> = Vec::new();
    for entry in peers {
        let Some(record) = entry.as_object() else { continue };
        let Some(name) = record.get("name").and_then(Value::as_str) else { continue };
        let units = name.encode_utf16().count();
        if units == 0 || units > 64 {
            continue;
        }
        let Some(caps) = record.get("caps") else { continue };
        if !advertises_term_open(caps) {
            continue;
        }
        targets.push(MeshPeerTarget { name: name.to_string() });
    }
    targets
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn offers_the_peers_whose_caps_advertise_term_open_in_listed_order() {
        let targets = peer_terminals(&json!({ "enabled": true, "peers": [
            { "name": "lab-vm-3", "caps": ["discover", "term.open"] },
            { "name": "reader", "caps": ["discover"] },
            { "name": "writer", "caps": { "allow": ["discover"], "ask": ["term.open"] } },
            { "name": "mapped", "caps": { "term.open": "ask" } },
            { "name": "denied", "caps": { "term.open": "deny" } },
            { "name": "" },
            { "no": "name" },
        ] }));
        assert_eq!(targets, vec![MeshPeerTarget { name: "lab-vm-3".into() }, MeshPeerTarget { name: "writer".into() }, MeshPeerTarget { name: "mapped".into() }]);
    }

    #[test]
    fn answers_nothing_for_a_mesh_off_payload_a_missing_list_or_junk() {
        assert!(peer_terminals(&Value::Null).is_empty());
        assert!(peer_terminals(&json!({ "enabled": false })).is_empty());
        assert!(peer_terminals(&json!({ "peers": "all" })).is_empty());
        assert!(peer_terminals(&Value::Null).is_empty());
    }

    #[test]
    fn advertises_term_open_is_false_for_a_cap_list_of_any_other_shape() {
        assert!(!advertises_term_open(&json!("term.open")));
        assert!(!advertises_term_open(&Value::Null));
        assert!(!advertises_term_open(&json!({ "other": ["term.open"] })));
        assert!(advertises_term_open(&json!({ "ask": ["term.open"] })));
    }

    #[test]
    fn reads_the_exact_caps_shape_mesh_peer_row_now_carries() {
        let payload = json!({
            "enabled": true,
            "peers": [
                { "name": "lab", "transport": "tls", "address": "lab:4784", "source": "ui", "pinned": true, "caps": { "allow": ["discover", "term.open"], "ask": [] } },
                { "name": "asked", "transport": "ssh", "address": "ci@box", "source": "config", "pinned": true, "caps": { "allow": ["discover"], "ask": ["term.open"] } },
                { "name": "none", "transport": "docker", "address": "c1", "source": "ui", "pinned": false, "caps": { "allow": [], "ask": [] } },
                { "name": "unprobed", "transport": "tls", "address": "far:4784", "source": "config", "pinned": false },
            ],
        });
        assert_eq!(peer_terminals(&payload), vec![MeshPeerTarget { name: "lab".into() }, MeshPeerTarget { name: "asked".into() }]);
    }

    #[test]
    fn bounds_a_name_to_64_utf16_code_units_as_javascript_measures_it() {
        let long = "x".repeat(65);
        let exact = "x".repeat(64);
        let emoji = "🦀".repeat(40);
        let targets = peer_terminals(&json!({ "peers": [
            { "name": long, "caps": ["term.open"] },
            { "name": exact, "caps": ["term.open"] },
            { "name": emoji, "caps": ["term.open"] },
        ] }));
        // 40 crab emoji are 80 UTF-16 code units (surrogate pairs), over the bound.
        assert_eq!(targets.len(), 1);
    }
}
