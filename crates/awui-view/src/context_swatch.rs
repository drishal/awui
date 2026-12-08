//! The context window's category colours, in one table (`src/web/context-swatch.ts`, ported): the
//! composer's ring, the capacity bar's slices, and the legend rows all read them from here, so one part
//! never takes a different hue in another surface. An id that is not named (a harness's own kind) takes
//! the next of the fallbacks, in the order the harness reported it. Pure: the colours are CSS tokens,
//! never values, and a unit test pins the mapping.

use serde::{Deserialize, Serialize};

/// One colour per known category, one meaning each: amber stays the "nearly full" tone, so system context is
/// brown; messages take the accent and instruction files the cool info colour (they were two near-identical
/// blues).
const SWATCH: [(&str, &str); 8] = [
    ("system", "var(--muted-text)"),
    ("system-prompt", "var(--muted-text)"),
    ("tools", "var(--thinking)"),
    ("system-tools", "var(--thinking)"),
    ("system-context", "var(--brown)"),
    ("instruction-files", "var(--info)"),
    ("skills", "var(--ok)"),
    ("messages", "var(--accent)"),
];

const FALLBACK: [&str; 3] = ["var(--orange)", "var(--rare)", "var(--text-2)"];

/// The colour of the category at index `i` of the harness's list; an unknown id cycles the fallbacks (`contextSwatch`).
pub fn context_swatch(id: &str, i: f64) -> String {
    if let Some((_, colour)) = SWATCH.iter().find(|(name, _)| *name == id) {
        return (*colour).into();
    }
    // JavaScript's `%` keeps the dividend's sign, so a negative index wraps through the add-back.
    let index = ((crate::words::js_round(i) as i64 % FALLBACK.len() as i64 + FALLBACK.len() as i64) % FALLBACK.len() as i64).max(0) as usize;
    FALLBACK[index].into()
}

/// The category fields the colour reads (`Pick<ContextCategory, "id">`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SwatchCategory {
    pub id: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gives_a_known_category_one_colour_whatever_its_index() {
        assert_eq!(context_swatch("messages", 0.0), "var(--accent)");
        assert_eq!(context_swatch("messages", 7.0), "var(--accent)");
        assert_eq!(context_swatch("tools", 2.0), "var(--thinking)");
        assert_eq!(context_swatch("skills", 1.0), "var(--ok)");
        assert_eq!(context_swatch("system", 4.0), "var(--muted-text)");
    }

    #[test]
    fn cycles_the_fallbacks_for_a_harness_s_own_kinds_in_the_order_it_reported_them() {
        assert_eq!(context_swatch("harness-kind", 0.0), "var(--orange)");
        assert_eq!(context_swatch("harness-kind", 1.0), "var(--rare)");
        assert_eq!(context_swatch("harness-kind", 2.0), "var(--text-2)");
        assert_eq!(context_swatch("harness-kind", 3.0), "var(--orange)");
    }
}
