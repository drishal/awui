//! A project's folder carries a monogram instead of a generic folder icon (`src/web/project-badge.ts`,
//! ported): its first letter, in one of four theme colours taken from the name. Derived, so it looks the
//! same on every device and needs nothing stored; a custom icon could sit on top later. A slot, not a hue
//! angle: rotating the accent goes grey in a low-saturation theme, while the four tokens (--badge-1..4) are
//! real theme roles.

use awui_api::project_icon::{ProjectIcon, glyph_name};
use serde::{Deserialize, Serialize};

/// The badge's letter and colour slot (`ProjectMonogram`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectMonogram {
    pub letter: String,
    /// 1..4: which of tokens.css's --badge-N colours the badge wears.
    pub slot: u8,
}

/// The first letter — Unicode letters and digits only, `?` when none — and a stable slot from the name's
/// code points (`projectMonogram`).
pub fn project_monogram(name: &str) -> ProjectMonogram {
    let trimmed = name.trim_matches(char::is_whitespace);
    let letter = trimmed
        .chars()
        .find(|ch| ch.is_alphabetic() || ch.is_numeric())
        .map(|ch| ch.to_uppercase().next().unwrap_or(ch).to_string())
        .unwrap_or_else(|| "?".into());
    let mut hash: u32 = 0;
    for ch in trimmed.chars() {
        hash = (hash.wrapping_mul(31)).wrapping_add(u32::from(ch));
    }
    ProjectMonogram { letter, slot: (hash % 4) as u8 + 1 }
}

/// The slot each of a set of projects wears (the sidebar's projects, in one list): its own hue from its name,
/// stepped on where the project before it in name order drew the same one. Four hues over three folders left
/// two of them the same colour by chance — `awui` and `dotfiles` both wore the teal — and a column of badges
/// that repeat says nothing. Name order, not drawn order, so a project keeps its hue from the folder heads to
/// the switch menu to the flat list's rows; past four projects the step only keeps neighbours apart
/// (`projectSlots`).
pub fn project_slots(names: &[String]) -> std::collections::BTreeMap<String, u8> {
    let mut unique: Vec<&String> = names.iter().collect();
    unique.sort();
    unique.dedup();
    let mut slots = std::collections::BTreeMap::new();
    let mut previous: Option<u8> = None;
    for name in unique {
        let own = project_monogram(name).slot;
        let slot = if previous.is_some_and(|previous| previous == own) { (own % 4) + 1 } else { own };
        slots.insert(name.clone(), slot);
        previous = Some(slot);
    }
    slots
}

/// What a badge draws (`badgeFace` in `ProjectBadge.tsx`): the person's text or glyph first, then the
/// repository's logo, then the glyph of what the folder holds; `Letter` is the monogram fallback.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BadgeFace {
    Text(String),
    Glyph(String),
    Logo,
    Letter,
}

/// The face precedence every badge follows, pick over logo over detected kind over letter.
pub fn badge_face(icon: Option<&ProjectIcon>) -> BadgeFace {
    let Some(icon) = icon else { return BadgeFace::Letter };
    if let Some(pick) = &icon.pick {
        if let Some(text) = pick.text.as_ref().filter(|text| !text.trim().is_empty()) {
            return BadgeFace::Text(text.clone());
        }
        if let Some(glyph) = &pick.glyph {
            return BadgeFace::Glyph(glyph.clone());
        }
    }
    if icon.logo == Some(true) {
        return BadgeFace::Logo;
    }
    if let Some(kind) = &icon.kind {
        return BadgeFace::Glyph(kind.clone());
    }
    BadgeFace::Letter
}

/// The hue a badge wears: the pick's hue (1..6), else the slot the sidebar set for the project set (1..4),
/// else the name's own slot. Tokens --badge-1..6 are the theme's to supply.
pub fn badge_hue(icon: Option<&ProjectIcon>, given: Option<u8>, name: &str) -> u8 {
    if let Some(hue) = icon.and_then(|icon| icon.pick.as_ref()).and_then(|pick| pick.hue) {
        return hue.clamp(1, 6);
    }
    given.unwrap_or_else(|| project_monogram(name).slot)
}

/// What "automatic" is for this project, in the picker's words: its logo, its kind's name lowercased, or its letter.
pub fn automatic_label(icon: Option<&ProjectIcon>) -> String {
    match icon {
        Some(icon) if icon.logo == Some(true) => "its logo".into(),
        Some(icon) if icon.kind.is_some() => glyph_name(icon.kind.as_deref().unwrap_or("")).to_lowercase(),
        _ => "its first letter".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_the_first_letter_in_one_of_the_four_badge_colours() {
        let badge = project_monogram("alpha");
        assert_eq!(badge.letter, "A");
        assert!((1..=4).contains(&badge.slot));
        assert_eq!(project_monogram("alpha"), badge);
    }

    #[test]
    fn skips_leading_punctuation_keeps_a_digit_and_has_an_answer_for_a_nameless_folder() {
        assert_eq!(project_monogram("  _wild-project").letter, "W");
        assert_eq!(project_monogram("42-answers").letter, "4");
        assert_eq!(project_monogram("émile").letter, "É");
        assert_eq!(project_monogram("   ").letter, "?");
    }

    #[test]
    fn gives_different_names_different_colours_mostly() {
        let slots: std::collections::BTreeSet<u8> = ["alpha", "beta", "gamma", "webui", "dotfiles"].iter().map(|n| project_monogram(n).slot).collect();
        assert!(slots.len() > 1);
    }

    #[test]
    fn gives_every_project_of_a_small_set_a_hue_of_its_own() {
        let names: Vec<String> = ["awui", "dotfiles", "drishal-notes"].iter().map(|s| s.to_string()).collect();
        let slots = project_slots(&names);
        let unique: std::collections::BTreeSet<u8> = slots.values().copied().collect();
        assert_eq!(unique.len(), 3, "three folders, three hues");
    }

    #[test]
    fn the_pick_wins_over_the_logo_over_the_detected_kind_over_the_letter() {
        use awui_api::project_icon::{ProjectIcon as Icon, ProjectIconPick};
        let icon = |pick: Option<ProjectIconPick>| Icon {
            kind: Some("nix".into()),
            logo: Some(true),
            pick,
        };
        assert_eq!(badge_face(Some(&icon(Some(ProjectIconPick { text: Some("Aa".into()), ..Default::default() })))), BadgeFace::Text("Aa".into()));
        assert_eq!(badge_face(Some(&icon(Some(ProjectIconPick { glyph: Some("flask".into()), ..Default::default() })))), BadgeFace::Glyph("flask".into()));
        assert_eq!(badge_face(Some(&icon(None))), BadgeFace::Logo);
        assert_eq!(
            badge_face(Some(&Icon { kind: Some("braces".into()), logo: None, pick: None })),
            BadgeFace::Glyph("braces".into())
        );
        assert_eq!(badge_face(None), BadgeFace::Letter);
        assert_eq!(badge_hue(Some(&icon(Some(ProjectIconPick { hue: Some(6), ..Default::default() }))), Some(2), "awui"), 6);
        assert_eq!(badge_hue(Some(&icon(None)), Some(3), "awui"), 3);
        assert_eq!(automatic_label(Some(&icon(None))), "its logo");
        assert_eq!(automatic_label(Some(&Icon { kind: Some("nix".into()), ..Default::default() })), "nix");
        assert_eq!(automatic_label(None), "its first letter");
    }

    #[test]
    fn is_stable_a_hue_depends_on_the_set_of_projects_not_on_the_order_they_are_drawn_in() {
        let one: Vec<String> = ["awui", "dotfiles", "drishal-notes"].iter().map(|s| s.to_string()).collect();
        let other: Vec<String> = ["drishal-notes", "awui", "dotfiles"].iter().map(|s| s.to_string()).collect();
        assert_eq!(project_slots(&other), project_slots(&one));
    }
}
