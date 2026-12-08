//! The count of chats that need attention and the browser tab's title, ported from
//! `src/web/attention.ts`. Canvas favicon drawing, Web Audio, storage, and browser event
//! listeners stay in the native host; the chime preference and device notification state
//! are supplied explicitly when a client needs them.

use std::collections::HashSet;

/// Count each chat once, whether it asks for an answer, finished out of sight, or both.
pub fn attention_count(asking: &[String], unread: &[String]) -> usize {
    asking.iter().chain(unread).collect::<HashSet<_>>().len()
}

/// Put the attention count before the title, capped at `99+`; zero leaves it unchanged.
pub fn title_with(count: u64, title: &str) -> String {
    if count == 0 { title.into() }
    else { format!("({}) {title}", if count > 99 { "99+".into() } else { count.to_string() }) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(values: &[&str]) -> Vec<String> { values.iter().map(|value| (*value).into()).collect() }

    #[test]
    fn counts_each_chat_once_and_puts_the_count_before_the_title() {
        assert_eq!(attention_count(&strings(&["a", "b"]), &strings(&["b", "c"])), 3);
        assert_eq!(title_with(0, "awui"), "awui");
        assert_eq!(title_with(2, "Chat · awui"), "(2) Chat · awui");
        assert_eq!(title_with(150, "awui"), "(99+) awui");
    }
}
