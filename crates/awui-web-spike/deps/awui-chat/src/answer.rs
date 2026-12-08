//! The portable request choice used by fixture and live views.

/// What the person pressed on a request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    Approve,
    Deny,
    Choice(String),
}
