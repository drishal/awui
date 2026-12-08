//! `src/web/commands.ts` against `awui_view::commands`.
mod common;
use awui_view::commands as c;
use common::{arg, check, str};
use serde_json::{json, Value};

fn commands(args: &[Value]) -> Vec<c::SlashCommand> { arg(args, 0) }
fn features(args: &[Value], i: usize) -> Option<c::CommandFeatures> { arg(args, i) }

#[test]
fn commands_answer_as_the_web_does() {
    check("commands", |fun, args| Some(match fun {
        "appCommands" => json!(c::app_commands(features(args, 0))),
        "mergeCommands" => json!(c::merge_commands(&commands(args), features(args, 1))),
        "matchCommands" => json!(c::match_commands(&commands(args), str(args, 1))),
        "slashMenu" => json!(c::slash_menu(&commands(args), str(args, 1))),
        "skillMenu" => json!(c::skill_menu(&commands(args), str(args, 1))),
        "isSkill" => json!(c::is_skill(&arg(args, 0))),
        "skillName" => json!(c::skill_name(&arg(args, 0))),
        "appCommand" => json!(c::app_command(str(args, 0))),
        "sideCommand" => json!(c::side_command(str(args, 0))),
        _ => return None,
    }));
}
