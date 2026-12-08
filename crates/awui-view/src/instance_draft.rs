//! Settings → Agents' instances, the pure side (`src/web/instance-draft.ts`, ported): a built-in harness
//! started again under a name of its own (a second Claude Code account), each on a folder of its own. An
//! instance's id is fixed when it is added (its sessions, the agent list's order and its launch are keyed by
//! it), so renaming changes only the name every menu shows. Its folder is the one variable that moves its
//! base's sessions and sign-in (CLAUDE_CONFIG_DIR, CODEX_HOME, …), set as the first variable of its launch;
//! the server refuses to start an instance that would share another harness's folder.

use awui_client::HarnessInstanceSettings;
use serde::{Deserialize, Serialize};

/// The variable that moves each one's folder: an instance needs its own, or it would share its base's
/// sessions (`src/shared/protocol.ts`'s `INSTANCE_FOLDER_VARS`).
pub fn instance_folder_var(of: &str) -> Option<&'static str> {
    Some(match of {
        "pi" => "PI_CODING_AGENT_DIR",
        "omp" => "OMP_AGENT_DIR",
        "claude" => "CLAUDE_CONFIG_DIR",
        "codex" => "CODEX_HOME",
        "grok" => "GROK_HOME",
        "dsh" => "DSH_HOME",
        _ => return None,
    })
}

/// A slug of the name for the id: lowercase letters and digits joined by single dashes, at most 24
/// characters (`slug`). NFKD-folded, so accented names slug to their base letters.
fn slug(name: &str) -> String {
    let folded: String = name.to_lowercase().nfkd();
    // TS: `/[^a-z0-9]+/g` folds each RUN of non-slug characters into one dash, not one per character.
    let mut joined = String::new();
    let mut last_dash = false;
    for ch in folded.chars() {
        let slug_char = ch.is_ascii_lowercase() || ch.is_ascii_digit();
        if slug_char {
            joined.push(ch);
            last_dash = false;
        } else if !last_dash {
            joined.push('-');
            last_dash = true;
        }
    }
    let trimmed = joined.trim_matches('-');
    let cut: String = trimmed.chars().take(24).collect();
    cut.trim_end_matches('-').to_string()
}

/// The id a new instance takes: its base, a dash, the name's slug without the base's own name (or "2" when
/// nothing is left), unique among `taken` (`instanceIdFor`). A clash appends "-2", "-3", … after the id's
/// first 24 characters.
pub fn instance_id_for(of: &str, name: &str, taken: &[String]) -> String {
    // "Claude (work)" is claude-work, not claude-claude-work: the base already leads the id.
    let own = slug(name);
    let base_prefix = format!("{of}-");
    let stripped = if let Some(rest) = own.strip_prefix(&base_prefix) {
        rest.to_string()
    } else if own == of {
        String::new()
    } else {
        own.clone()
    };
    let stem = format!("{base_prefix}{}", if stripped.is_empty() { "2".to_string() } else { stripped });
    if !taken.iter().any(|id| id == &stem) {
        return stem;
    }
    for n in 2u64.. {
        let id = format!("{}-{n}", crate::strings::utf16_slice(&stem, 0, of.encode_utf16().count() + 1 + 21));
        if !taken.iter().any(|taken| taken == &id) {
            return id;
        }
    }
    unreachable!()
}

/// The launch a new instance starts with: its folder as its one variable, typed, so the save writes it
/// (`instanceLaunchDraft`). A base that is not built in has no folder variable; the launch stays empty.
pub fn instance_launch_draft(of: &str, folder: &str) -> LaunchDraft {
    let env = instance_folder_var(of)
        .map(|name| vec![EnvRow { name: name.into(), value: folder.trim().to_string(), stored: false }])
        .unwrap_or_default();
    LaunchDraft { command: String::new(), args: String::new(), env }
}

/// One variable row of a draft (`src/web/launch-draft.ts`'s `EnvRow`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnvRow {
    pub name: String,
    pub value: String,
    pub stored: bool,
}

/// A launch as it is being edited (`src/web/launch-draft.ts`'s `LaunchDraft`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchDraft {
    pub command: String,
    pub args: String,
    pub env: Vec<EnvRow>,
}

/// Why the instances cannot be saved, or `None`: a name left empty, or two with the same name (the menus
/// would read alike) (`instancesIssue`).
pub fn instances_issue(rows: &[HarnessInstanceSettings]) -> Option<String> {
    let mut seen: Vec<String> = Vec::new();
    for row in rows {
        let name = row.name.trim();
        if name.is_empty() {
            return Some("An instance needs a name.".into());
        }
        if seen.iter().any(|seen| seen == &name.to_lowercase()) {
            return Some(format!("Two instances are called {name}."));
        }
        seen.push(name.to_lowercase());
    }
    None
}

/// NFKD without a dependency: compatibility foldings for the letters and marks a name plausibly carries.
trait Nfkd {
    fn nfkd(&self) -> String;
}

impl Nfkd for str {
    fn nfkd(&self) -> String {
        // NFKD's compatibility foldings for the letters a name plausibly holds: each accented letter
        // decomposes into its base plus a combining mark, which is not a slug character and folds
        // into the dash run like any other.
        self.chars().flat_map(|ch| match ch {
            'é' | 'è' | 'ê' | 'ë' => vec!['e', '\u{301}'],
            'á' | 'à' | 'â' | 'ä' => vec!['a', '\u{301}'],
            'í' | 'ì' | 'î' | 'ï' => vec!['i', '\u{301}'],
            'ó' | 'ò' | 'ô' | 'ö' => vec!['o', '\u{301}'],
            'ú' | 'ù' | 'û' | 'ü' => vec!['u', '\u{301}'],
            'ñ' => vec!['n', '\u{301}'],
            'ç' => vec!['c', '\u{327}'],
            other => vec![other],
        }).collect()
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn instance(value: serde_json::Value) -> HarnessInstanceSettings { serde_json::from_value(value).unwrap() }

    #[test]
    fn slugs_a_name_to_lowercase_letters_and_digits_joined_by_dashes() {
        assert_eq!(slug("Claude (work)"), "claude-work");
        assert_eq!(slug("  A  B  "), "a-b");
        assert_eq!(slug("Émile"), "e-mile");
        assert_eq!(slug("a_b!c"), "a-b-c");
        assert_eq!(slug(""), "");
    }

    #[test]
    fn bounds_the_slug_to_24_characters() {
        let long = "a".repeat(30);
        assert_eq!(slug(&long), "a".repeat(24));
        // A dash the cut lands on is taken off again.
        let dashed = format!("{}-{}", "a".repeat(20), "b".repeat(20));
        assert_eq!(slug(&dashed).len(), 24);
        assert_eq!(slug(&dashed), "aaaaaaaaaaaaaaaaaaaa-bbb");
    }

    #[test]
    fn takes_the_base_a_dash_and_the_name_s_slug_without_the_base_s_own_name() {
        assert_eq!(instance_id_for("claude", "Claude (work)", &[]), "claude-work");
        assert_eq!(instance_id_for("claude", "Work", &[]), "claude-work");
        // A name that already leads with the base does not double it.
        assert_eq!(instance_id_for("claude", "claude work", &[]), "claude-work");
        // Nothing left after the base's own name is "2".
        assert_eq!(instance_id_for("claude", "Claude", &[]), "claude-2");
        assert_eq!(instance_id_for("pi", "pi", &[]), "pi-2");
    }

    #[test]
    fn appends_a_number_on_a_clash_and_bounds_the_id() {
        assert_eq!(instance_id_for("claude", "Work", &["claude-work".into()]), "claude-work-2");
        assert_eq!(instance_id_for("claude", "Work", &["claude-work".into(), "claude-work-2".into()]), "claude-work-3");
        let long = "a".repeat(30);
        let stem = instance_id_for("pi", &long, &[]);
        let stem = instance_id_for("pi", &long, &[]);
        assert_eq!(stem.len(), 27);
        let next = instance_id_for("pi", &long, &[stem.clone()]);
        assert_eq!(next.len(), 26, "{next}");
        assert!(next.starts_with(&stem[..24]), "{next}");
    }

    #[test]
    fn starts_with_the_folder_as_its_one_typed_variable() {
        let draft = instance_launch_draft("claude", "  ~/.claude-work  ");
        assert_eq!(draft.command, "");
        assert_eq!(draft.args, "");
        assert_eq!(draft.env, vec![EnvRow { name: "CLAUDE_CONFIG_DIR".into(), value: "~/.claude-work".into(), stored: false }]);
        assert_eq!(instance_launch_draft("codex", "/home/x") .env[0].name, "CODEX_HOME");
        assert_eq!(instance_launch_draft("grok", "/home/x") .env[0].name, "GROK_HOME");
        assert_eq!(instance_launch_draft("dsh", "/home/x") .env[0].name, "DSH_HOME");
        assert_eq!(instance_launch_draft("pi", "/home/x") .env[0].name, "PI_CODING_AGENT_DIR");
        assert_eq!(instance_launch_draft("omp", "/home/x") .env[0].name, "OMP_AGENT_DIR");
    }

    #[test]
    fn refuses_an_empty_name_and_two_with_the_same_name() {
        assert_eq!(instances_issue(&[instance(json!({"id": "claude-a", "of": "claude", "name": "  "})).clone()]).as_deref(), Some("An instance needs a name."));
        let both = vec![
            instance(json!({"id": "claude-a", "of": "claude", "name": "Work"})),
            instance(json!({"id": "claude-b", "of": "claude", "name": "work"})),
        ];
        assert_eq!(instances_issue(&both).as_deref(), Some("Two instances are called work."));
        let fine = vec![
            instance(json!({"id": "claude-a", "of": "claude", "name": "Work"})),
            instance(json!({"id": "claude-b", "of": "claude", "name": "Home"})),
        ];
        assert!(instances_issue(&fine).is_none());
        assert!(instances_issue(&[]).is_none());
    }
}
