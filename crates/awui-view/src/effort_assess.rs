//! The effort slider's inline assessment and ordered keyboard description: real levels only, a model-default
//! stop named as itself rather than a phantom rank, and factual Home/End/arrow words. Strings are pure;
//! a native client supplies a custom level namer if its model catalog uses different wording.

/// A thinking level as a person reads it. The empty level is the model default rather than a stop among the levels.
pub fn title_of(level: &str) -> String {
    if level.is_empty() { return "Model default".into(); }
    level_title(level)
}

/// The shared config-summary casing. Explicitly mirrors the web's single exported level title.
fn level_title(level: &str) -> String {
    if level == "xhigh" { return "Extra high".into(); }
    let mut chars = level.chars();
    chars.next().map_or_else(String::new, |first| first.to_uppercase().collect::<String>() + chars.as_str())
}

/// The selected stop as "1 of N" among the real levels, or the default's own title. Null outside the stops.
pub fn assess_of(levels: &[String], value: usize) -> Option<String> { assess_of_with_names(levels, value, title_of) }

/// `assess_of` with an explicit namer, corresponding to the web's optional callback.
pub fn assess_of_with_names(levels: &[String], value: usize, names: impl Fn(&str) -> String) -> Option<String> {
    let has_default = levels.first().is_some_and(String::is_empty);
    let real_count = levels.len().saturating_sub(usize::from(has_default));
    let level = levels.get(value)?;
    if level.is_empty() { Some(names(level)) } else { Some(format!("{} of {}", value + 1 - usize::from(has_default), real_count)) }
}

/// Stops weakest to strongest, followed by the keys that move them. Absent for a single stop.
pub fn order_desc_of(levels: &[String]) -> Option<String> { order_desc_of_with_names(levels, title_of) }

/// `order_desc_of` with an explicit namer.
pub fn order_desc_of_with_names(levels: &[String], names: impl Fn(&str) -> String) -> Option<String> {
    if levels.len() <= 1 { return None; }
    Some(format!("Stops, weakest to strongest: {}. Arrow keys move one stop; Home to the first stop, End to the last; Page Up and Page Down move two.", levels.iter().map(|level| names(level)).collect::<Vec<_>>().join(", ")))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn levels(values: &[&str]) -> Vec<String> { values.iter().map(|value| (*value).into()).collect() }

    #[test]
    fn counts_the_chosen_level_among_real_levels() {
        assert_eq!(assess_of(&levels(&["off", "low", "high"]), 0).as_deref(), Some("1 of 3"));
        assert_eq!(assess_of(&levels(&["off", "low", "high"]), 1).as_deref(), Some("2 of 3"));
        assert_eq!(assess_of(&levels(&["off", "low", "high"]), 2).as_deref(), Some("3 of 3"));
    }

    #[test]
    fn model_default_is_not_a_rank() {
        assert_eq!(assess_of(&levels(&["", "low", "high"]), 0).as_deref(), Some("Model default"));
        assert_eq!(assess_of(&levels(&["", "low", "high"]), 1).as_deref(), Some("1 of 2"));
        assert_eq!(assess_of(&levels(&["", "low", "high"]), 2).as_deref(), Some("2 of 2"));
        assert_eq!(assess_of(&levels(&["low", "high"]), 0).as_deref(), Some("1 of 2"));
        assert_eq!(assess_of(&levels(&["low", "high"]), 1).as_deref(), Some("2 of 2"));
    }

    #[test]
    fn outside_stops_is_null() {
        assert_eq!(assess_of(&levels(&["low", "high"]), 5), None);
        assert_eq!(assess_of(&[] , 0), None);
    }

    #[test]
    fn names_stops_and_key_movements() {
        assert_eq!(order_desc_of(&levels(&["", "low", "high"])).as_deref(), Some("Stops, weakest to strongest: Model default, Low, High. Arrow keys move one stop; Home to the first stop, End to the last; Page Up and Page Down move two."));
        assert_eq!(order_desc_of(&levels(&["high"])), None);
        assert_eq!(order_desc_of(&[]), None);
    }

    #[test]
    fn custom_titles_are_honoured_and_xhigh_matches_config() {
        let custom = |level: &str| if level.is_empty() { "Default".into() } else { level.to_uppercase() };
        assert_eq!(assess_of_with_names(&levels(&["", "low", "high"]), 0, custom).as_deref(), Some("Default"));
        assert_eq!(assess_of_with_names(&levels(&["", "low", "high"]), 1, custom).as_deref(), Some("1 of 2"));
        assert_eq!(order_desc_of_with_names(&levels(&["", "low"]), custom).as_deref(), Some("Stops, weakest to strongest: Default, LOW. Arrow keys move one stop; Home to the first stop, End to the last; Page Up and Page Down move two."));
        assert_eq!(title_of("xhigh"), "Extra high");
    }
}
