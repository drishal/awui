//! A folder's path as a person reads it in the sidebar's project menu (`src/web/project-path.ts`, ported):
//! relative to the home folder, and cut in the middle so both ends survive — where it lives (`~`) and what
//! it is (`~/…/dotfiles`). The old menu let the browser ellipsise the left of a full path, which kept the
//! tail but lost the root, so two folders under different roots read alike. Pure, and unit-tested.

use serde::{Deserialize, Serialize};

/// `~` for the home folder, and `/` after it: "/home/me/projects/dotfiles" -> "~/projects/dotfiles" (`homePath`).
pub fn home_path(full: &str, home: &str) -> String {
    if home.is_empty() {
        return full.into();
    }
    let base = home.strip_suffix('/').unwrap_or(home);
    if full == base {
        return "~".into();
    }
    match full.strip_prefix(&format!("{base}/")) {
        Some(rest) => format!("~/{rest}"),
        None => full.into(),
    }
}

/// A path with its middle taken out when it is longer than `max`: the root stays (home, or the first folder of
/// an absolute path) and the tail stays whole, so "~/projects/awui/.awui/worktrees/x" reads "~/…/worktrees/x"
/// (`middlePath`).
pub fn middle_path(text: &str, max: f64) -> String {
    if crate::strings::utf16_len(text) <= max as usize {
        return text.into();
    }
    let parts: Vec<&str> = text.split('/').filter(|part| !part.is_empty()).collect();
    let root = if text.starts_with("~/") {
        "~".to_string()
    } else if text.starts_with('/') {
        format!("/{}", parts.first().copied().unwrap_or(""))
    } else {
        String::new()
    };
    // TS: `root === "~" ? parts : parts.slice(root ? 1 : 0)` — a "/"-rooted path loses its first folder.
    let rest: Vec<&str> = if root == "~" { parts.clone() } else { parts[(if root.is_empty() { 0 } else { 1 })..].to_vec() };
    let tail = rest.last().copied().unwrap_or(text);
    let prefix = if root.is_empty() { "…/".to_string() } else { format!("{root}/…/") };
    // One last segment longer than the room there is: keep its own end, which is the name that matters.
    if crate::strings::utf16_len(&prefix) + crate::strings::utf16_len(tail) > max as usize {
        let keep = (max as i64 - 1).max(0) as usize;
        let units: Vec<u16> = tail.encode_utf16().collect();
        let from = units.len().saturating_sub(keep);
        return format!("…{}", crate::strings::utf16_slice(tail, from, units.len()));
    }
    let mut kept = tail.to_string();
    let mut i = rest.len() as i64 - 2;
    while i >= 1 {
        let next = format!("{}/{kept}", rest[i as usize]);
        if crate::strings::utf16_len(&prefix) + crate::strings::utf16_len(&next) > max as usize {
            break;
        }
        kept = next;
        i -= 1;
    }
    format!("{prefix}{kept}")
}

/// The menu's one line for a folder: home-relative when it is under home, middle-cut when it is long (`shortPath`).
pub fn short_path(full: &str, home: &str, max: f64) -> String {
    middle_path(&home_path(full, home), max)
}

/// The default cut the menu uses (`shortPath`'s `max = 30`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShortPathDefault;

pub const SHORT_PATH_MAX: f64 = 30.0;

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: &str = "/home/drisha";

    #[test]
    fn replaces_the_home_folder_with_tilde_and_leaves_a_path_outside_it_alone() {
        assert_eq!(home_path(&format!("{HOME}/projects/dotfiles"), HOME), "~/projects/dotfiles");
        assert_eq!(home_path(HOME, HOME), "~");
        assert_eq!(home_path("/srv/projects/dotfiles", HOME), "/srv/projects/dotfiles");
        // A sibling that merely starts with the same letters is not under home.
        assert_eq!(home_path("/home/drishal-other/x", HOME), "/home/drishal-other/x");
    }

    #[test]
    fn keeps_a_short_path_as_it_is() {
        assert_eq!(middle_path("~/projects/dotfiles", 30.0), "~/projects/dotfiles");
    }

    #[test]
    fn cuts_the_middle_and_keeps_the_home_root_and_the_folder_s_own_name() {
        assert_eq!(middle_path("~/projects/awui/.awui/worktrees/branch-very-long", 24.0), "~/…/branch-very-long");
    }

    #[test]
    fn keeps_the_first_folder_of_a_path_outside_home() {
        let cut = middle_path("/srv/projects/awui/.awui/worktrees/branch", 20.0);
        assert!(cut.starts_with("/srv/…/"), "{cut}");
        assert!(cut.ends_with("branch"), "{cut}");
        assert!(crate::strings::utf16_len(&cut) <= 20, "{cut}");
    }

    #[test]
    fn keeps_the_end_of_one_very_long_folder_name() {
        let cut = middle_path("~/projects/a-folder-name-that-goes-on-and-on", 18.0);
        assert!(cut.starts_with('…'), "{cut}");
        assert!(crate::strings::utf16_len(&cut) <= 18, "{cut}");
        assert!(cut.ends_with("and-on"), "{cut}");
    }

    #[test]
    fn reads_a_workspace_root_the_way_the_menu_prints_it() {
        // The e2e sandbox's projects sit under /tmp; the menu shows where they live and what they are.
        let text = short_path("/tmp/awui-sand-9f2c/projects/alpha", HOME, SHORT_PATH_MAX);
        assert_eq!(text, "/tmp/…/projects/alpha");
        assert!(crate::strings::utf16_len(&text) < crate::strings::utf16_len("/tmp/awui-sand-9f2c/projects/alpha"));
        assert_eq!(short_path(&format!("{HOME}/dotfiles"), HOME, SHORT_PATH_MAX), "~/dotfiles");
    }

    #[test]
    fn keeps_an_empty_home_s_path_whole() {
        assert_eq!(home_path("/srv/x", ""), "/srv/x");
    }
}
