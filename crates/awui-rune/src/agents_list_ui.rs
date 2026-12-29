//! Settings → Agents' list of agents (`AgentsCard.tsx`): Team bots, delegation roles, shared profiles and start presets
//! are one record now, so this lists Team's bots and opens Team's own bot editor over Settings. Each change saves at once
//! through the bot routes, never through the Settings form's Save. Add starters creates the four specialists whose names
//! are free, each on the caller's harness until the person picks one; the person's own agent of that name is kept.

use awui_view::session_groups::BotProfile;
use rune::{El, GrowthSpec, Transition, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize};

use crate::State;
use crate::theme;
use crate::ui::{icon, icon_button, icons};

/// What a row says under the name: when to use it, then how it runs when delegated (the web's `agentLine`).
pub fn line(bot: &BotProfile, workspaces: &[awui_client::Workspace]) -> String {
    let word = |key: &str| bot.extra.get(key).and_then(|v| v.as_str()).map(str::trim).filter(|v| !v.is_empty());
    let route = word("route").or_else(|| bot.role.as_deref().map(str::trim).filter(|v| !v.is_empty())).unwrap_or("No route yet: delegating agents see its name");
    let mut how = vec![if word("access") == Some("write") { "may change files" } else { "read-only" }];
    if word("isolation") == Some("worktree") { how.push("own worktree"); }
    if bot.extra.get("followCaller").and_then(|v| v.as_bool()) == Some(true) { how.push("caller's harness"); }
    let mut how: Vec<String> = how.into_iter().map(str::to_string).collect();
    // A project no longer open still counts, so the line never claims fewer than the agent holds.
    let names: Vec<&str> = bot.extra.get("projects").and_then(|v| v.as_array()).into_iter().flatten().filter_map(|id| id.as_str())
        .map(|id| workspaces.iter().find(|w| w.id == id).map_or("a closed project", |w| w.name.as_str())).collect();
    if !names.is_empty() { how.push(format!("only in {}", names.join(", "))); }
    format!("{route} · {}", how.join(" · "))
}

/// The starters whose names no agent holds yet.
fn missing(s: &State) -> Vec<awui_api::DelegationRoleSettings> {
    let taken: Vec<String> = s.team.bots.as_deref().unwrap_or_default().iter().map(|bot| awui_api::agent_slug(&bot.name)).collect();
    awui_api::starter_roles().into_iter().filter(|role| !taken.contains(&role.id)).collect()
}

fn start_harness(s: &State) -> Option<String> {
    s.team.harnesses.iter().find(|harness| harness.available).map(|harness| harness.id.clone())
}

fn add_starters(s: &mut State) {
    let (Some(base), Some(harness)) = (s.base.clone(), start_harness(s)) else { return };
    let bodies: Vec<serde_json::Value> = missing(s).into_iter().map(|role| serde_json::json!({
        "name": awui_api::agent_name_of(&role.id),
        "harnessId": harness,
        "instructions": role.prompt.unwrap_or_default(),
        "route": role.route,
        "access": role.access,
        "isolation": role.isolation,
        "followCaller": true,
    })).collect();
    let (tx, rx) = std::sync::mpsc::channel();
    s.bot_rx = Some(rx);
    std::thread::spawn(move || {
        let value = awui_client::Client::new(&base).map_err(|e| e.to_string()).and_then(|client| bodies.into_iter().try_for_each(|body| client.create_bot(body).map(|_| ()).map_err(|e| e.to_string())));
        let _ = tx.send(crate::team_ui::BotReply::Starters { value });
    });
}

/// The agents as one block under the Agents row: a card per agent with its Edit button, then New agent and Add starters.
pub fn editor(s: &State, editable: bool) -> El {
    let t = &s.theme;
    let mut list = col().key("team-agent-rows").role("list").label("Agents").w_full().gap(8.0).growth(GrowthSpec::default());
    let bots = s.team.bots.as_deref().unwrap_or_default();
    if bots.is_empty() {
        list = list.child(text(if s.team.bots.is_some() { "None yet." } else { "Reading the agents…" }).font(theme::small()).color(t.muted));
    }
    for bot in bots {
        let id = bot.id.clone();
        let mut edit = icon_button(format!("team-agent-{}-edit", bot.id), icons::SETTINGS, &format!("Edit {}", bot.name), t.muted, t);
        if editable { edit = edit.on_press(move |s: &mut State| crate::team_ui::open_editor(s, Some(&id))); }
        let harness = bot.harness_id.as_deref().unwrap_or_default();
        let mark = match s.team.harnesses.iter().find(|h| h.id == harness) {
            Some(status) => crate::start_extras_ui::harness_mark_el(status, 18.0, t.text_2, &format!("team-agent-{}-mark", bot.id)),
            None => crate::start_extras_ui::fallback_mark_el(18.0, t.text_2, &format!("team-agent-{}-mark", bot.id)),
        };
        list = list.child(
            row().key(format!("team-agent-{}", bot.id)).role("listitem").w_full().min_h(52.0).px(12.0).py(6.0).gap(10.0).center_y().radius(12.0).fill(t.hover()).border(1.0, t.hairline())
                .transition(Transition::opacity()).transition_motion(theme::ENTER, theme::LEAVE)
                .child(mark)
                .child(col().grow(1.0).min_w(0.0).gap(2.0).child(text(bot.name.clone()).font(theme::small()).color(t.text).truncate()).child(text(line(bot, &s.sessions.workspaces)).font(theme::label()).color(t.muted).truncate()))
                .child(edit),
        );
    }
    let can_add = editable && start_harness(s).is_some();
    let mut new = Button::new("New agent").variant(ButtonVariant::Ghost).control_size(ControlSize::Small).leading(icon("team-agent-new-plus", icons::PLUS, 12.0, t.text_2));
    if can_add { new = new.on_press(|s: &mut State| crate::team_ui::open_editor(s, None)); }
    let free = !missing(s).is_empty() && s.team.bots.is_some();
    let mut starters = Button::new("Add starters").variant(ButtonVariant::Ghost).control_size(ControlSize::Small);
    if can_add && free { starters = starters.on_press(add_starters); }
    let mut block = col().key("team-agents").w_full().gap(8.0).child(list).child(row().gap(8.0)
        .child(new.build(&s.kit).key("team-agent-new").opacity(if can_add { 1.0 } else { 0.5 }))
        .child(starters.build(&s.kit).key("team-agent-starters").opacity(if can_add && free { 1.0 } else { 0.5 })));
    if let Some(lists) = crate::agent_shelf_ui::lists(s, editable) { block = block.child(lists); }
    if let Some(error) = &s.team.error { block = block.child(text(error.clone()).font(theme::small()).color(t.danger).wrap()); }
    block.child(el())
}
