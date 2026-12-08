//! Model admission rules for agent-delegated work, from `src/shared/model-policy.ts`. An allowlist is the outer ceiling;
//! a denied model is always refused, including a narrower mode or harness override. Globs cover the full canonical
//! `harness/provider/model` key: `*` stays within one `/` segment and `**` may cross it. Regex syntax is literal.
//! Matching runs on UTF-16 code units because JavaScript's regex `?` consumes one code unit, not one Unicode scalar.

use serde::{Deserialize, Serialize};

fn trim_js(text: &str) -> &str { text.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}') }


fn matches_glob(rule: &[u16], value: &[u16], double_stars: bool) -> bool {
    if rule.is_empty() { return value.is_empty(); }
    if rule[0] == b'*' as u16 {
        let double = double_stars && rule.get(1) == Some(&(b'*' as u16));
        let rest = if double { &rule[2..] } else { &rule[1..] };
        for end in 0..=value.len() {
            if (double || value[..end].iter().all(|unit| *unit != b'/' as u16)) && matches_glob(rest, &value[end..], double_stars) { return true; }
        }
        return false;
    }
    if rule[0] == b'?' as u16 { return !value.is_empty() && value[0] != b'/' as u16 && matches_glob(&rule[1..], &value[1..], double_stars); }
    !value.is_empty() && rule[0] == value[0] && matches_glob(&rule[1..], &value[1..], double_stars)
}

fn glob_segment(value: &str, rule: &str) -> bool {
    // escapeRegexp followed by wildcard substitution is equivalent to literal matching plus these two wildcards.
    matches_glob(&rule.encode_utf16().collect::<Vec<_>>(), &value.encode_utf16().collect::<Vec<_>>(), false)
}

/// Match one full `harness/provider/model` glob against a canonical model key.
pub fn model_rule_matches(rule: &str, harness_id: &str, model: Option<&str>) -> bool {
    let source = trim_js(rule);
    if source.is_empty() { return false; }
    let (harness_rule, model_rule) = source.split_once('/').map_or((source, None), |(harness, model)| (harness, Some(model)));
    glob_segment(harness_id, harness_rule) && model_rule.is_none_or(|rule| matches_glob(&rule.encode_utf16().collect::<Vec<_>>(), &model.unwrap_or("").encode_utf16().collect::<Vec<_>>(), true))
}

/// A configuration's outer allowlist and its always-winning deny list. `None` is an absent allowlist, not an empty one.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelPolicy { #[serde(default, skip_serializing_if = "Option::is_none")] pub allowed_models: Option<Vec<String>>, #[serde(default, skip_serializing_if = "Option::is_none")] pub denied_models: Option<Vec<String>> }

/// Whether this effective target is permitted. With no allowlist, everything not denied is allowed.
pub fn model_allowed(policy: &ModelPolicy, harness_id: &str, model: Option<&str>) -> bool {
    let allowed = policy.allowed_models.as_deref().unwrap_or_default().iter().any(|rule| model_rule_matches(rule, harness_id, model));
    let denied = policy.denied_models.as_deref().unwrap_or_default().iter().any(|rule| model_rule_matches(rule, harness_id, model));
    !denied && (policy.allowed_models.is_none() || allowed)
}

/// Which configured allow patterns a refusal can name, never an unbounded full model catalog.
pub fn allowed_model_alternatives(policy: &ModelPolicy, harness_id: &str) -> Vec<String> {
    policy.allowed_models.as_deref().unwrap_or_default().iter().filter(|rule| rule.starts_with(&format!("{harness_id}/")) || model_rule_matches(rule, harness_id, Some(""))).map(|rule| trim_js(rule).to_string()).filter(|rule| !rule.is_empty()).take(16).collect()
}

/// Why the effective model is not allowed and which finite alternatives may be used.
pub fn model_refusal(policy: &ModelPolicy, harness_id: &str, model: Option<&str>, source: Option<&str>) -> String {
    let key = format!("{harness_id}/{}", model.unwrap_or("(harness default)"));
    let alternatives = allowed_model_alternatives(policy, harness_id);
    format!("Model {key}{} is not allowed by orchestration. {}{}", source.map_or(String::new(), |source| format!(" from {source}")), if alternatives.is_empty() { "No model alternatives are allowed for this harness. ".into() } else { format!("Allowed alternatives: {}. ", alternatives.join(", ")) }, if policy.allowed_models.is_none() { "Denied models win over the default allow-all rule." } else { "The allowlist is an outer ceiling: a narrower permission mode cannot restore access." })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn policy(allowed: Option<&[&str]>, denied: Option<&[&str]>) -> ModelPolicy { ModelPolicy { allowed_models: allowed.map(|rules| rules.iter().map(|rule| (*rule).into()).collect()), denied_models: denied.map(|rules| rules.iter().map(|rule| (*rule).into()).collect()) } }

    #[test]
    fn globs_cover_full_segments_and_double_stars_cross_slashes() {
        for (rule, harness, model, yes) in [
            ("pi/*", "pi", "a", true), ("pi/*", "pi", "a/b", false), ("pi/*", "other", "a", false),
            ("pi/**", "pi", "a/b", true), ("pi/a?c", "pi", "abc", true), ("pi/a?c", "pi", "ac", false),
            ("pi/[ab].+", "pi", "[ab].+", true), ("pi/[ab].+", "pi", "aX", false),
            ("pi*/provider/model", "pi-v2", "provider/model", true), ("pi*/provider/model", "other", "provider/model", false),
        ] {
            assert_eq!(model_rule_matches(rule, harness, Some(model)), yes, "{rule} vs {harness}/{model}");
        }
        assert!(model_rule_matches("pi", "pi", None));
        assert!(!model_rule_matches("pi", "other", None));
        assert!(!model_rule_matches("  ", "pi", Some("x")));
    }

    #[test]
    fn denies_win_and_allowlist_is_an_outer_ceiling() {
        assert!(model_allowed(&policy(None, None), "pi", None));
        assert!(!model_allowed(&policy(None, Some(&["pi/**"])), "pi", None));
        assert!(model_allowed(&policy(Some(&["pi/provider/**"]), None), "pi", Some("provider/good")));
        assert!(!model_allowed(&policy(Some(&[]), None), "pi", Some("provider/good")));
        assert!(!model_allowed(&policy(Some(&["pi/provider/**"]), Some(&["pi/provider/bad"])), "pi", Some("provider/bad")));
    }

    #[test]
    fn refusal_names_at_most_sixteen_relevant_alternatives() {
        let alternatives = allowed_model_alternatives(&policy(Some(&["pi/a", "other/b", "pi/**", "pi/c"]), None), "pi");
        assert_eq!(alternatives, ["pi/a", "pi/**", "pi/c"]);
        assert_eq!(model_refusal(&ModelPolicy::default(), "pi", None, Some("permission mode")), "Model pi/(harness default) from permission mode is not allowed by orchestration. No model alternatives are allowed for this harness. Denied models win over the default allow-all rule.");
    }
}
