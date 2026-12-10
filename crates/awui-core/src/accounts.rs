//! Opaque native provider account choices, never credentials or identities.
//! The adapter runs the harness's own listing command at the boundary; these
//! normalizers keep its text details out of the wire (`src/server/accounts.ts`).

use serde_json::{Value, json};

/// A pin id is a provider slug and a one-based account slot of at most two digits.
pub fn valid_account_id(id: &str) -> bool {
    if id.is_empty() || id.encode_utf16().count() > 66 { return false; }
    let Some((provider, index)) = id.split_once(':') else { return false; };
    !provider.is_empty()
        && id.encode_utf16().count() <= 66
        && provider.chars().next().is_some_and(|c| c.is_ascii_alphanumeric())
        && provider.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        && !index.starts_with('0')
        && (1..=2).contains(&index.len())
        && index.bytes().all(|byte| byte.is_ascii_digit())
}

/// Parse the provider's numbered list, including only its selected marker, never the account text.
pub fn parse_provider_list(provider: &str, output: &str) -> Vec<Value> {
    let mut accounts = Vec::new();
    for line in output.lines() {
        let trimmed = line.trim_start();
        let Some(digits) = trimmed.find(|c: char| !c.is_ascii_digit()).filter(|at| *at > 0) else { continue };
        let mut punctuation = trimmed[digits..].chars();
        if !matches!(punctuation.next(), Some('.' | ')')) || !punctuation.next().is_some_and(char::is_whitespace) { continue; }
        let Ok(index) = trimmed[..digits].parse::<u32>() else { continue };
        if !(1..=64).contains(&index) { continue; }
        let lower = line.to_ascii_lowercase();
        let current = line.contains("*current*") || line.contains("• active") || lower.trim_end().ends_with("(active)")
            || lower.trim_end().ends_with("[active]") || lower.trim_end().ends_with("(current)") || lower.trim_end().ends_with("[current]")
            || lower.trim_end().ends_with("(selected)") || lower.trim_end().ends_with("[selected]");
        let mut account = json!({ "provider": provider, "index": index, "id": format!("{provider}:{index}"), "supported": true });
        if current { account["current"] = Value::Bool(true); }
        accounts.push(account);
    }
    accounts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn account_choices_keep_neither_tokens_nor_identity_text() {
        assert_eq!(parse_provider_list("anthropic", " 1. person@example.invalid [current]\n2) another-person\nignored\n0. none\n65. too many\n"), vec![
            json!({"provider":"anthropic","index":1,"id":"anthropic:1","supported":true,"current":true}),
            json!({"provider":"anthropic","index":2,"id":"anthropic:2","supported":true}),
        ]);
        assert!(valid_account_id("anthropic:64"));
        assert!(!valid_account_id("anthropic:0"));
        assert!(!valid_account_id("anthropic:100"));
        assert!(!valid_account_id("two:1:3"));
        // The TypeScript field-bound check counts UTF-16 units, not Unicode scalar values.
        let long = format!("{}:1", "x".repeat(63));
        assert!(valid_account_id(&long));
    }
}
