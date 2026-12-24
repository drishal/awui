//! Credential shapes the book refuses or blanks, ported from pi-book's
//! privacy.ts with the same two regexes the TypeScript port uses.
use std::sync::OnceLock;
use regex::Regex;

const SECRET: &str = r"(?i)(Bearer\s+[a-zA-Z0-9._~+/-]{12,}|sk-[A-Za-z0-9_-]{16,}|gh[pousr]_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{20,}|AKIA[0-9A-Z]{16}|xox[baprs]-[A-Za-z0-9-]{10,}|-----BEGIN [A-Z ]*PRIVATE KEY|eyJ[A-Za-z0-9_-]{20,}\.[A-Za-z0-9_-]{10,}|\b[a-f0-9]{40,}\b|(?:api[_-]?key|token|secret|password)\s*[:=]\s*\S{8,})";
const REDACT: &str = r"(?i)(Bearer\s+[a-zA-Z0-9._~+/-]{12,}|sk-[A-Za-z0-9_-]{16,}|gh[pousr]_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{20,}|AKIA[0-9A-Z]{16}|xox[baprs]-[A-Za-z0-9-]{10,}|eyJ[A-Za-z0-9_-]{20,}\.[A-Za-z0-9_-]{10,}(?:\.[A-Za-z0-9_-]+)?|(?:api[_-]?key|token|secret|password)\s*[:=]\s*\S{8,})";

fn secret() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(SECRET).expect("constant regex"))
}
fn redact_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(REDACT).expect("constant regex"))
}

/// Whether text looks like a credential the book refuses to store.
pub fn looks_secret(text: &str) -> bool {
    secret().is_match(text)
}

/// Blank credentials inside an appendix body; bare 40-hex ids stay.
pub fn redact(text: &str) -> String {
    redact_re().replace_all(text, "[redacted]").into_owned()
}
