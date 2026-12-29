//! Settings → Agents' Lineups and Recipes (`AgentShelf.tsx`), under the agent list. Both are plain lists on the native
//! server, read with the roster; a server without them leaves them None and neither is drawn. Switching a lineup opens
//! what it would change under its row, and Apply saves those agents one by one, each save a version the bot editor can
//! restore. A delete's Undo is the toast's, as it is for a theme, and puts the same one back.

use awui_view::lineups::{Lineup, LineupAgent, Recipe, lineup_changes, lineup_line, lineup_of, recipe_line, seat_words};
use rune::{El, GrowthSpec, TextEdit, TextStyle, Transition, col, el, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, TextInput};
use serde_json::{Value, json};

use crate::State;
use crate::theme;
use crate::ui::{icon_button, icons};

#[derive(Default)]
pub struct ShelfState {
    pub lineups: Option<Vec<Lineup>>,
    pub recipes: Option<Vec<Recipe>>,
    /// The lineup whose changes are shown.
    pub open: Option<String>,
    pub name: TextEdit,
    pub busy: bool,
    pub error: Option<String>,
    /// Its own channel: the bot editor's would drop this answer when it asks something itself.
    pub rx: Option<std::sync::mpsc::Receiver<Reply>>,
}

pub enum Reply {
    Saved(Result<(), String>),
    Switched(Result<(), String>),
    Deleted { kind: &'static str, id: String, name: String, item: Value, value: Result<(), String> },
}

fn run(s: &mut State, work: impl FnOnce(&awui_client::Client) -> Result<(), String> + Send + 'static, reply: impl FnOnce(Result<(), String>) -> Reply + Send + 'static) {
    let Some(base) = s.base.clone() else { return };
    let shelf = &mut s.team.shelf;
    if shelf.busy { return; }
    (shelf.busy, shelf.error) = (true, None);
    let (tx, rx) = std::sync::mpsc::channel();
    shelf.rx = Some(rx);
    std::thread::spawn(move || {
        let value = awui_client::Client::new(&base).map_err(|e| e.to_string()).and_then(|client| work(&client));
        let _ = tx.send(reply(value));
    });
}

pub fn apply_reply(s: &mut State, reply: Reply) {
    s.team.shelf.busy = false;
    let value = match reply {
        Reply::Saved(value) => { if value.is_ok() { s.team.shelf.name = TextEdit::default(); } value }
        Reply::Switched(value) => { if value.is_ok() { s.team.shelf.open = None; } value }
        Reply::Deleted { kind, id, name, item, value } => {
            if value.is_ok() {
                s.toasts.push_with_action(&format!("{kind}-{id}"), &format!("Deleted “{name}”"), "Undo", s.now, move |s: &mut State| {
                    let (id, item) = (id.clone(), item.clone());
                    // Nothing typed since is lost: only a save clears the name.
                    run(s, move |client| client.put_shelf(kind, &id, item).map(|_| ()).map_err(|e| e.to_string()), Reply::Switched);
                });
            }
            value
        }
    };
    s.team.shelf.error = value.err();
    crate::team_ui::refresh(s);
}

fn save(s: &mut State) {
    let lineup = lineup_of(&s.team.shelf.name.text, s.team.bots.as_deref().unwrap_or_default());
    if lineup.id.is_empty() || lineup.agents.is_empty() { return; }
    run(s, move |client| client.put_shelf("lineups", &lineup.id, json!(lineup)).map(|_| ()).map_err(|e| e.to_string()), Reply::Saved);
}

fn switch(s: &mut State, id: &str) {
    let bots = s.team.bots.as_deref().unwrap_or_default();
    let Some(lineup) = s.team.shelf.lineups.iter().flatten().find(|lineup| lineup.id == id) else { return };
    let changes: Vec<(String, String, Value)> = lineup_changes(lineup, bots).into_iter().map(|(bot, LineupAgent { model, thinking_level, .. })| {
        let mut body = json!({ "model": model, "thinkingLevel": thinking_level });
        if let Some(revision) = bot.extra.get("revision") { body["baseRevision"] = revision.clone(); }
        (bot.id.clone(), bot.name.clone(), body)
    }).collect();
    run(s, move |client| {
        let count = changes.len();
        // One agent in a running room must not keep the rest from switching.
        let refused: Vec<String> = changes.into_iter().filter_map(|(id, name, body)| client.patch_bot(&id, body).err().map(|e| format!("{name}: {e}"))).collect();
        if refused.is_empty() { Ok(()) } else { Err(format!("Switched {} of {count}. {}", count - refused.len(), refused.join(" "))) }
    }, Reply::Switched);
}

fn button(s: &State, key: String, label: &str, name: String, variant: ButtonVariant, on: bool, press: impl Fn(&mut State) + 'static) -> El {
    let mut button = Button::new(label.to_string()).variant(variant).control_size(ControlSize::Small);
    if on { button = button.on_press(press); }
    button.build(&s.kit).key(key).label(name).opacity(if on { 1.0 } else { 0.5 })
}

fn card(s: &State, key: String, title: &str, line: String, actions: El) -> El {
    let t = &s.theme;
    col().key(key).role("listitem").w_full().radius(12.0).fill(t.hover()).border(1.0, t.hairline()).growth(GrowthSpec::default())
        .transition(Transition::opacity()).transition_motion(theme::ENTER, theme::LEAVE)
        .child(row().w_full().min_h(52.0).px(12.0).py(6.0).gap(10.0).center_y()
            .child(col().grow(1.0).min_w(0.0).gap(2.0).child(text(title.to_string()).font(theme::small()).color(t.text).truncate()).child(text(line).font(theme::label()).color(t.muted).truncate()))
            .child(actions))
}

fn delete(s: &State, kind: &'static str, id: &str, name: &str, item: Value, live: bool) -> El {
    let mut x = icon_button(format!("{kind}-{id}-delete"), icons::X, &format!("Delete {name}"), s.theme.muted, &s.theme);
    if live {
        let (id, name) = (id.to_string(), name.to_string());
        x = x.on_press(move |s: &mut State| {
            let (id, name, item, target) = (id.clone(), name.clone(), item.clone(), id.clone());
            run(s, move |client| client.delete_shelf(kind, &target).map(|_| ()).map_err(|e| e.to_string()), move |value| Reply::Deleted { kind, id, name, item, value });
        });
    }
    x
}

/// Both lists, or nothing on a server that keeps neither.
pub fn lists(s: &State, editable: bool) -> Option<El> {
    let t = &s.theme;
    let shelf = &s.team.shelf;
    let (lineups, recipes) = (shelf.lineups.as_ref()?, shelf.recipes.as_ref()?);
    let bots = s.team.bots.as_deref().unwrap_or_default();
    let live = editable && !shelf.busy;
    let head = |label: &str, hint: &str| el().w_full().pt(12.0).child(crate::settings_ui::row_text(t, label, hint));
    let mut block = col().key("agent-shelf").w_full().gap(8.0).child(head("Lineups", "A name for the model and level each agent runs on now. Switching shows what changes first."));

    let mut list = col().key("lineup-rows").role("list").label("Lineups").w_full().gap(8.0).growth(GrowthSpec::default());
    for lineup in lineups {
        let changes = lineup_changes(lineup, bots);
        let shown = shelf.open.as_deref() == Some(lineup.id.as_str()) && !changes.is_empty();
        let id = lineup.id.clone();
        let actions = row().gap(10.0).center_y()
            .child(button(s, format!("lineup-{id}-switch"), "Switch", format!("Switch to {}", lineup.name), ButtonVariant::Outline, live && !changes.is_empty(), {
                let id = id.clone();
                move |s: &mut State| s.team.shelf.open = if s.team.shelf.open.as_deref() == Some(id.as_str()) { None } else { Some(id.clone()) }
            }).expanded(shown))
            .child(delete(s, "lineups", &id, &lineup.name, json!(lineup), live));
        let mut item = card(s, format!("lineup-{id}"), &lineup.name, lineup_line(lineup, bots), actions);
        if shown {
            let mut what = col().key(format!("lineup-{id}-changes")).label(format!("What {} changes", lineup.name)).w_full().px(12.0).pt(6.0).pb(12.0).gap(4.0);
            for (bot, to) in changes {
                let words = format!("{} → {}", seat_words(bot.model.as_deref(), bot.thinking_level.as_deref()), seat_words(to.model.as_deref(), to.thinking_level.as_deref()));
                what = what.child(row().w_full().gap(6.0).child(text(bot.name.clone()).font(TextStyle::new(13.0, 600.0).lh(19.5)).color(t.text)).child(text(words).font(theme::small()).color(t.text_2).wrap().grow(1.0).min_w(0.0)));
            }
            item = item.child(what.child(row().pt(6.0).gap(8.0)
                .child(button(s, format!("lineup-{id}-apply"), "Apply", format!("Apply {}", lineup.name), ButtonVariant::Contrast, live, move |s: &mut State| switch(s, &id)))
                .child(button(s, format!("lineup-{}-cancel", lineup.id), "Cancel", "Cancel".into(), ButtonVariant::Ghost, live, |s: &mut State| s.team.shelf.open = None))));
        }
        list = list.child(item);
    }
    if !lineups.is_empty() { block = block.child(list); }
    let next = lineup_of(&shelf.name.text, bots);
    let label = if lineups.iter().any(|lineup| lineup.id == next.id) { "Replace lineup" } else { "Save as a lineup" };
    let field = TextInput::new(&shelf.name).label("Lineup name").placeholder("Name this lineup").width(Some(220.0)).read_only(!editable).on_edit(|s: &mut State| &mut s.team.shelf.name).build(&s.kit).key("lineup-name");
    block = block.child(row().w_full().gap(8.0).center_y().child(field)
        .child(button(s, "lineup-save".into(), label, label.into(), ButtonVariant::Ghost, live && !next.id.is_empty() && !bots.is_empty(), save)));

    block = block.child(head("Recipes", "Worker plans kept to use again. Ask an agent to keep a plan as a recipe, then to run it by name."));
    if recipes.is_empty() {
        block = block.child(text("None yet.").font(theme::small()).color(t.muted));
    } else {
        let mut list = col().key("recipe-rows").role("list").label("Recipes").w_full().gap(8.0).growth(GrowthSpec::default());
        for recipe in recipes {
            list = list.child(card(s, format!("recipe-{}", recipe.id), &recipe.title, recipe_line(recipe), delete(s, "recipes", &recipe.id, &recipe.title, json!(recipe), live)));
        }
        block = block.child(list);
    }
    if let Some(error) = &shelf.error { block = block.child(text(error.clone()).font(theme::small()).color(t.danger).wrap()); }
    Some(block)
}

/// Two lineups and a recipe for the stills and tests, one lineup opened on what it would change.
pub fn sample() -> ShelfState {
    let lineups = serde_json::from_value(json!([
        { "id": "everyday", "name": "Everyday", "agents": [{ "botId": "atlas", "model": "deepseek-v4.1-flash" }, { "botId": "scout", "model": "sonnet-4.6" }] },
        { "id": "deep-review", "name": "Deep review", "agents": [{ "botId": "atlas", "model": "opus-4.6", "thinkingLevel": "high" }, { "botId": "scout", "model": "opus-4.6", "thinkingLevel": "xhigh" }] },
    ])).ok();
    let recipes = serde_json::from_value(json!([{ "id": "trace-and-fix", "title": "Trace and fix", "maxParallel": 1, "tasks": [
        { "id": "trace", "prompt": "Trace {{bug}}", "dependsOn": [] }, { "id": "fix", "prompt": "Fix {{bug}}", "dependsOn": ["trace"] }, { "id": "verify", "prompt": "Run {{test command}}", "dependsOn": ["fix"] },
    ] }])).ok();
    ShelfState { lineups, recipes, open: Some("deep-review".into()), ..Default::default() }
}
