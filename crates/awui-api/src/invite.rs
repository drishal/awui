//! Limited-session invitations (`src/server/grants.ts`, `/api/invites`): the panel's list, the
//! grant vocabulary it may assign, and the one-time link returned at creation. The secret is
//! never read back: it exists only inside the link the server hands out once.
use serde::{Deserialize, Serialize};

/// One invitation as the panel lists it: never its secret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Invite {
    pub id: String,
    pub name: String,
    pub grants: Vec<String>,
    pub created_at: i64,
}

/// `GET /api/invites`: every invitation, newest first, and the fixed grants it may carry.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InvitesReply {
    pub invites: Vec<Invite>,
    pub all: Vec<String>,
}

/// `POST /api/invites`: only the one-time path (`/login?invite=…&key=…`) is kept. The secret field
/// beside it is deliberately not decoded, so it cannot be logged or shown again from memory.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InviteCreated {
    pub url: String,
}
