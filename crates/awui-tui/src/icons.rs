//! Every mark the client draws, in two sets: Nerd Fonts' Codicons by default, and characters any font has for
//! `tui_icons: unicode`. A mark is one cell and always has a space after it, since a patched font may draw it wider.
//! Codepoints follow Nerd Fonts 3.4's registry (glyphnames.json).
use awui_core::user_config::UserConfig;
use awui_view::model::Kind;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Set { #[default] Nerd, Unicode }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Read, Edit, Write, Run, Test, Search, Web, Agents, Plan, Mcp, Other, Script, Eval,
    Thought, Answer, Agent, Running, Failed, Waiting, Stopped, Opened, Closed, Notice, Compaction,
    TaskDone, TaskActive, TaskPending, TaskCancelled, OpenChat, Unread, Project,
}

impl Set {
    pub fn parse(value: Option<&str>) -> Self { if value == Some("unicode") { Self::Unicode } else { Self::Nerd } }
    /// A valid environment override wins over the file; unknown words leave the default.
    pub fn from_sources(config: Option<&UserConfig>, environment: Option<&str>) -> Self {
        Self::parse(environment.filter(|value| matches!(*value, "nerd" | "unicode")).or_else(|| config.and_then(|config| config.tui_icons.as_deref())))
    }

    pub fn mark(self, mark: Mark) -> &'static str {
        let (nerd, plain) = match mark {
            Mark::Read => ("\u{ea7b}", "●"), Mark::Edit => ("\u{ea73}", "●"), Mark::Write => ("\u{eb4b}", "●"), Mark::Run => ("\u{ea85}", "●"),
            Mark::Test => ("\u{ea79}", "●"), Mark::Search => ("\u{ea6d}", "●"), Mark::Web => ("\u{eb01}", "●"), Mark::Agents => ("\u{ea7e}", "●"),
            Mark::Plan => ("\u{eab3}", "●"), Mark::Mcp => ("\u{eb2d}", "●"), Mark::Other => ("\u{eb6d}", "●"), Mark::Script => ("\u{eac4}", "●"), Mark::Eval => ("\u{ebaf}", "●"),
            Mark::Thought => ("\u{ea61}", "◇"), Mark::Answer => ("\u{ea6b}", "●"), Mark::Agent => ("\u{eb99}", "●"), Mark::Running => ("\u{eb19}", "*"),
            Mark::Failed => ("\u{ea87}", "!"), Mark::Waiting => ("\u{eb32}", "?"), Mark::Stopped => ("\u{ead7}", "–"), Mark::Opened => ("\u{eab4}", "▾"), Mark::Closed => ("\u{eab6}", "›"),
            Mark::Notice => ("\u{ea74}", "·"), Mark::Compaction => ("\u{eaf5}", "·"),
            Mark::TaskDone => ("\u{eba4}", "x"), Mark::TaskActive => ("\u{eb2c}", ">"), Mark::TaskPending => ("\u{ebb5}", " "), Mark::TaskCancelled => ("\u{eabd}", "-"),
            Mark::OpenChat => ("\u{ea70}", "●"), Mark::Unread => ("\u{ea71}", "•"), Mark::Project => ("\u{ea83}", ""),
        };
        if self == Self::Nerd { nerd } else { plain }
    }
}

pub fn of(kind: Kind) -> Mark {
    match kind {
        Kind::Read => Mark::Read, Kind::Edit => Mark::Edit, Kind::Write => Mark::Write, Kind::Command => Mark::Run, Kind::Script => Mark::Script, Kind::Test => Mark::Test,
        Kind::Search => Mark::Search, Kind::Web => Mark::Web, Kind::Agent => Mark::Agents, Kind::Plan => Mark::Plan, Kind::Mcp => Mark::Mcp, Kind::Other => Mark::Other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn environment_chooses_the_set_and_defaults_to_nerd_fonts() {
        let config = UserConfig { tui_icons: Some("unicode".into()), ..Default::default() };
        assert_eq!(Set::from_sources(Some(&config), None), Set::Unicode);
        assert_eq!(Set::from_sources(Some(&config), Some("nerd")), Set::Nerd);
        assert_eq!(Set::from_sources(Some(&config), Some("invalid")), Set::Unicode);
        assert_eq!(Set::from_sources(None, None), Set::Nerd);
        assert_eq!(Set::from_sources(None, Some("unicode")), Set::Unicode);
    }

    #[test]
    fn every_call_mark_is_one_cell_in_both_sets() {
        for kind in [Kind::Read, Kind::Edit, Kind::Write, Kind::Command, Kind::Script, Kind::Test, Kind::Search, Kind::Web, Kind::Agent, Kind::Plan, Kind::Mcp, Kind::Other] {
            for set in [Set::Nerd, Set::Unicode] { assert_eq!(crate::text::width(set.mark(of(kind))), 1, "{kind:?}"); }
        }
    }
}
