//! Server-owned routines: a prompt on a cadence in one project. The dialog reads every list from the
//! server; creates, toggles and one-off runs are explicit actions. No new harness starts on opening it.
//! `routine_schedule` owns cadence validation and the words, so a native row matches the web's.

use rune::{Color, El, TextEdit, Transition, col, el, row, text};
use awui_view::routine_schedule::{RoutineCadence, cadence_label, cadence_problem, zone_problem};

use crate::theme;
use crate::ui::{icon_button, icons};
use crate::State;

/// Value-preserving JSON: newer routine fields survive editing an older routine's enabled flag.
pub type Routine = serde_json::Value;

#[derive(Default)]
pub struct RoutinesState {
    pub open: bool,
    pub list: Option<Vec<Routine>>,
    pub runs: Vec<Routine>,
    pub projects: Vec<(String,String)>,
    pub heartbeats: Vec<Routine>,
    pub error: Option<String>,
    pub busy: bool,
    pub creating: bool,
    pub name: TextEdit,
    pub prompt: TextEdit,
    pub precheck: TextEdit,
    pub timezone: TextEdit,
    pub minute: TextEdit,
    pub hour: TextEdit,
    pub weekday: TextEdit,
    pub cron: TextEdit,
    pub once: TextEdit,
    pub kind: String,
    pub harness: TextEdit,
    pub workspace: TextEdit,
    pub bot: TextEdit,
    pub room: TextEdit,
}

pub struct RoutineRead {
    pub routines: Vec<Routine>,
    pub runs: Vec<Routine>,
    pub projects: Vec<(String,String)>,
    pub heartbeats: Vec<Routine>,
}

pub enum Reply {
    Read(Result<RoutineRead, String>),
    Changed(Result<Routine, String>),
}

pub fn open(s: &mut State) {
    s.routines.open = true;
    if !s.routines.open { s.routines.minute = TextEdit::new("00"); s.routines.hour = TextEdit::new("09"); s.routines.weekday = TextEdit::new("1"); s.routines.kind = "daily".into(); s.routines.cron = TextEdit::new("0 9 * * 1-5"); }
    if s.team.bots.is_none() { crate::team_ui::open_sidebar(s); }
    s.routines.creating = s.routines.list.as_ref().is_none_or(|list| list.is_empty());
    if s.base.is_none() { s.routines.list = Some(samples()); s.routines.runs = sample_runs(); s.routines.creating = false; s.routines.name.text.clear(); s.routines.prompt.text.clear(); s.routines.harness = TextEdit::new("pi"); s.routines.workspace = TextEdit::new("w"); s.routines.projects = vec![("w".into(),"awui".into())]; s.routines.kind = "daily".into(); s.routines.hour = TextEdit::new("09"); s.routines.minute = TextEdit::new("00"); s.routines.weekday = TextEdit::new("1"); s.routines.cron = TextEdit::new("0 9 * * 1-5"); return; }
    if s.team.harnesses.is_empty() && s.base.is_some() { crate::team_ui::refresh(s); }
    refresh(s);
}

pub fn read(base: &str) -> Result<RoutineRead, String> {
    let client = awui_client::Client::new(base).map_err(|e| e.to_string())?;
    let routines = client.routines().map_err(|e| e.to_string())?;
    let runs = client.routine_runs(12).map_err(|e| e.to_string())?;
    let list = routines["routines"].as_array().cloned().unwrap_or_default();
    let history = runs["runs"].as_array().cloned().unwrap_or_default();
    let projects = client.list_sessions().map_err(|e|e.to_string())?.workspaces.into_iter().map(|workspace|(workspace.id,workspace.name)).collect();
    let heartbeats = client.heartbeats().ok().and_then(|value|value["heartbeats"].as_array().cloned()).unwrap_or_default();
    Ok(RoutineRead { routines: list, runs: history, heartbeats, projects })
}

pub fn refresh(s: &mut State) {
    let Some(base) = s.base.clone() else { return };
    let (tx, rx) = std::sync::mpsc::channel();
    s.routine_rx = Some(rx);
    std::thread::spawn(move || { let _ = tx.send(Reply::Read(read(&base))); });
}

pub fn apply(s: &mut State, reply: Reply) {
    match reply {
        Reply::Read(Ok(read)) => { s.routines.list = Some(read.routines); s.routines.runs = read.runs; s.routines.heartbeats = read.heartbeats; s.routines.projects = read.projects;
            if s.routines.harness.text.is_empty() { s.routines.harness.text = s.team.harnesses.iter().find(|harness|harness.available).map(|harness|harness.id.clone()).unwrap_or_default(); } s.routines.error = None; s.routines.busy = false; }
        Reply::Read(Ok(read)) if s.routines.workspace.text.is_empty() => { s.routines.workspace.text = read.projects.first().map(|project|project.0.clone()).unwrap_or_default(); }
        Reply::Read(Err(error)) | Reply::Changed(Err(error)) => { s.routines.error = Some(error); s.routines.busy = false; }
        Reply::Changed(Ok(_)) => { s.routines.busy = false; s.routines.creating = false; refresh(s); }
    }
}

pub fn samples() -> Vec<Routine> {
    vec![
        serde_json::json!({"id":"morning","name":"Morning review","prompt":"Review the changes from yesterday, check the tests and summarize the risks.","harnessId":"pi","workspaceId":"w","cadence":{"kind":"daily","hour":9,"minute":0},"precheck":"git diff --quiet || true","timezone":"Europe/Berlin","botId":"atlas","roomId":null,"enabled":true,"nextRunAt":(crate::wall_ms()+14_400_000.0) as i64,"lastRunAt":1_799_900_000_000i64,"lastRunOutcome":"posted","lastRunDetail":"Two checks passed; one screenshot needs a review."}),
        serde_json::json!({"id":"weekly","name":"Release evidence","prompt":"Collect today's build and test evidence.","harnessId":"claude","workspaceId":"w","cadence":{"kind":"weekly","weekday":5,"hour":17,"minute":30},"precheck":"","timezone":"","botId":"scout","roomId":"release","enabled":false,"nextRunAt":(crate::wall_ms()+86_400_000.0) as i64,"lastRunAt":null,"lastRunOutcome":null,"lastRunDetail":null}),
    ]
}

pub fn cancel_heartbeat(s: &mut State, id: String) {
    let Some(base) = s.base.clone() else { return };
    if std::env::args().any(|arg|arg=="--scene") { return; }
    s.routines.busy = true;
    let (tx,rx) = std::sync::mpsc::channel(); s.routine_rx=Some(rx);
    std::thread::spawn(move || {let _=tx.send(Reply::Changed(awui_client::Client::new(&base).and_then(|client|client.delete_heartbeat(&id)).map(|_|serde_json::Value::Null).map_err(|e|e.to_string())));});
}

fn sample_runs() -> Vec<Routine> { vec![serde_json::json!({"id":"run1","routineId":"morning","outcome":"posted","detail":"Checked the room transcript and its mention routing."})] }

/// One routine's enabled toggle must include every field the server's replacement requires.
pub fn routine_toggle(routine: &Routine) -> Routine {
    let mut next = routine.clone();
    next["enabled"] = serde_json::Value::Bool(!routine["enabled"].as_bool().unwrap_or(false));

    next
}

pub fn routine_draft(s: &State) -> Result<Routine, String> {
    let draft = &s.routines;
    if draft.name.text.trim().is_empty() || draft.prompt.text.trim().is_empty() { return Err("Name the routine and write its prompt.".into()); }
    if draft.harness.text.trim().is_empty() || draft.workspace.text.trim().is_empty() { return Err("Choose a harness and a project.".into()); }
    if !s.team.harnesses.iter().any(|harness| harness.available && harness.id == draft.harness.text) { return Err("Choose an available harness.".into()); }
    if s.base.is_some() && !s.routines.projects.iter().any(|(id,_)| id == &draft.workspace.text) { return Err("Choose a project from the server.".into()); }
    let timezone = draft.timezone.text.trim();
    if let Some(problem) = zone_problem(timezone) { return Err(problem); }
    let number = |text: &str, name: &str, min: f64, max: f64| {
        let value = text.trim().parse::<f64>().map_err(|_| format!("{name} must be a whole number."))?;
        if value.fract() != 0.0 || !(min..=max).contains(&value) { return Err(format!("{name} must be between {min} and {max}.")); }
        Ok(value)
    };
    let minute = number(&draft.minute.text,"Minute",0.0,59.0)?;
    let hour = number(&draft.hour.text,"Hour",0.0,23.0)?;
    let weekday = number(&draft.weekday.text,"Weekday",0.0,6.0)?;
    let cadence = match draft.kind.as_str() {
        "hourly" => RoutineCadence::Hourly { minute },
        "weekdays" => RoutineCadence::Weekdays { hour, minute },
        "weekly" => RoutineCadence::Weekly { weekday, hour, minute },
        "cron" => RoutineCadence::Cron { expr: draft.cron.text.trim().into() },
        "once" => RoutineCadence::Once { at: draft.once.text.trim().parse::<f64>().map_err(|_| "A one-time run takes epoch milliseconds, in the future.".to_string())? },
        _ => RoutineCadence::Daily { hour, minute },
    };
    if let Some(problem) = cadence_problem(&cadence, crate::wall_ms(), timezone) { return Err(problem); }
    let bot = draft.bot.text.trim();
    if !bot.is_empty() {
        let profile = s.team.bots.as_ref().and_then(|bots| bots.iter().find(|profile| profile.id == bot)).ok_or("Choose a bot from the room's roster, or leave it empty.")?;
        if profile.harness_id.as_deref().unwrap_or("") != draft.harness.text { return Err(format!("{} runs on {}; pick that agent or no bot.",profile.name,profile.harness_id.as_deref().unwrap_or(""))); }
    }
    let room = draft.room.text.trim();
    if !room.is_empty() && !s.team.rooms.as_ref().is_some_and(|rooms| rooms.iter().any(|candidate| candidate.id == room && !candidate.archived)) { return Err("Choose an active room, or leave the destination as a chat.".into()); }
    let hook = serde_json::Value::Null;
    let bot = if bot.is_empty() { serde_json::Value::Null } else { bot.into() };
    let room = if room.is_empty() { serde_json::Value::Null } else { room.into() };
    Ok(serde_json::json!({
        "name": draft.name.text.trim(), "prompt": draft.prompt.text.trim(), "harnessId": draft.harness.text,
        "workspaceId": draft.workspace.text, "cadence": cadence, "precheck": draft.precheck.text.trim(),
        "timezone": timezone, "until": null, "maxRuns": null, "graceMinutes": 0,
        "botId": bot, "roomId": room, "hook": hook,
    }))
}

pub fn create(s: &mut State) { send(s, routine_draft(s)); }
pub fn change(s: &mut State, routine: Routine) { send(s, Ok(routine)); }

fn send(s: &mut State, body: Result<Routine, String>) {
    let Ok(body) = body else { s.routines.error = body.err(); return };
    if std::env::args().any(|arg|arg=="--scene") { s.routines.error = Some("Scene captures are read-only. Open a live window to change routines.".into()); return; }
    let Some(base) = s.base.clone() else { return };
    if s.routines.busy { return; }
    s.routines.busy = true; s.routines.error = None;
    let (tx, rx) = std::sync::mpsc::channel();
    s.routine_rx = Some(rx);
    std::thread::spawn(move || {
        let value = awui_client::Client::new(&base).and_then(|client| {
            // The saved object already carries its hook. Do not manufacture a replacement secret here.
            let value = client.put_routine(body);
            value.map(|_| serde_json::Value::Null)
        }).map_err(|e| e.to_string());
        let _ = tx.send(Reply::Changed(value));
    });
}

pub fn delete(s: &mut State, id: String) {
    let Some(base) = s.base.clone() else { return };
    if std::env::args().any(|arg|arg=="--scene") { return; }
    s.routines.busy = true;
    let (tx, rx) = std::sync::mpsc::channel(); s.routine_rx = Some(rx);
    std::thread::spawn(move || { let _ = tx.send(Reply::Changed(awui_client::Client::new(&base).and_then(|client| client.delete_routine(&id)).map(|_| serde_json::Value::Null).map_err(|e| e.to_string()))); });
}

pub fn run_now(s: &mut State, id: String) {
    let Some(base) = s.base.clone() else { return };
    if std::env::args().any(|arg|arg=="--scene") { return; }
    s.routines.busy = true;
    let (tx, rx) = std::sync::mpsc::channel(); s.routine_rx = Some(rx);
    std::thread::spawn(move || { let _ = tx.send(Reply::Changed(awui_client::Client::new(&base).and_then(|client| client.run_routine(&id)).map(|_| serde_json::Value::Null).map_err(|e| e.to_string()))); });
}

fn field(s: &State, key: &str, label: &str, placeholder: &str, edit: &TextEdit, set: fn(&mut RoutinesState) -> &mut TextEdit, area: bool) -> El {
    let t=&s.theme;
    let mut input = if area {rune_kit::TextArea::new(edit).plain().label(label.to_string()).width(None).placeholder(placeholder.to_string()).on_edit(move |s: &mut State| set(&mut s.routines)).build(&s.kit)} else {rune_kit::TextInput::new(edit).plain().label(label.to_string()).width(None).placeholder(placeholder.to_string()).on_edit(move |s: &mut State| set(&mut s.routines)).build(&s.kit)};
    input = input.key(format!("routine-field-{key}"));
    col().key(format!("routine-row-{key}")).w_full().gap(4.0).child(text(label.to_string()).font(theme::label()).color(t.muted)).child(row().w_full().min_h(36.0).px(10.0).py(if area {8.0} else {0.0}).radius(8.0).fill(t.hover()).border(1.0,t.hairline()).child(input))
}

fn routine(s: &State, routine: &Routine, index: usize) -> El {
    let t=&s.theme;
    let id=routine["id"].as_str().unwrap_or("").to_string();
    let name=routine["name"].as_str().unwrap_or("Routine").to_string();
    let enabled=routine["enabled"].as_bool().unwrap_or(false);
    let cadence: RoutineCadence=serde_json::from_value(routine["cadence"].clone()).unwrap_or(RoutineCadence::Daily{hour:9.0,minute:0.0});
    let next=routine["nextRunAt"].as_f64().map_or_else(|| "no further run".into(),|at| if at<=crate::wall_ms() {"no further run".into()} else {format!("next in {}",awui_view::words::format_span(at-crate::wall_ms()))});
    let bot=s.team.bots.as_ref().and_then(|bots| bots.iter().find(|bot| Some(bot.id.as_str())==routine["botId"].as_str()).map(|bot|bot.name.clone()));
    let room=s.team.rooms.as_ref().and_then(|rooms|rooms.iter().find(|room|Some(room.id.as_str())==routine["roomId"].as_str()).map(|room|room.name.clone()));
    let mut facts = format!("{} · {}",cadence_label(&cadence,""),next);
    if let Some(bot)=bot {facts.push_str(&format!(" · as {bot}"));}
    if let Some(room)=room {facts.push_str(&format!(" · into {room}"));}
    let mut card=crate::github_ui::card(t,&format!("routine-{id}"),vec![
        col().w_full().px(12.0).py(10.0).gap(5.0)
            .child(row().w_full().gap(8.0).center_y().child(crate::controls::switch(s,format!("routine-enable-{id}"),enabled,&format!("Enable {name}"),{let routine=routine.clone();move |s: &mut State|change(s, routine_toggle(&routine))})).child(text(name.clone()).font(theme::heading()).color(t.text).truncate().grow(1.0).min_w(0.0))
            .child(crate::github_ui::button(s,&format!("routine-run-{id}"),"Run now",rune_kit::ButtonVariant::Outline,{let id=id.clone();move |s: &mut State|run_now(s,id.clone())}))
            .child(icon_button(format!("routine-delete-{id}"),icons::X,&format!("Delete {name}"),t.muted,t).on_press({let id=id.clone();move |s: &mut State|delete(s,id.clone())})))
            .child(text(facts).font(theme::label()).color(t.muted).wrap())
    ]).key(format!("routine-card-{index}"));
    if let Some(outcome)=routine["lastRunOutcome"].as_str() {
        let detail = routine["lastRunDetail"].as_str().map(|detail|format!(" — {detail}")).unwrap_or_default();
        card=card.child(row().w_full().px(12.0).pb(10.0).child(text(format!("{outcome}{detail}")).font(theme::small()).color(if outcome=="failed" {t.danger} else {t.ok}).wrap()));
    }
    for run in s.routines.runs.iter().filter(|run|run["routineId"].as_str()==Some(id.as_str())).take(3) {
        card=card.child(row().w_full().px(12.0).pb(7.0).gap(8.0).child(icon_button(format!("routine-history-{id}"),icons::CLOCK,"Recent run",t.muted,t).size(20.0,20.0)).child(text(format!("{} · {}",run["outcome"].as_str().unwrap_or(""),run["detail"].as_str().unwrap_or("no detail"))).font(theme::label()).color(t.text_2).wrap()));
    }
    card
}
fn set_routine_harness(s: &mut State, id: String) { s.routines.harness.text = id; }
fn set_routine_workspace(s: &mut State, id: String) { s.routines.workspace.text = id; }
fn set_routine_bot(s: &mut State, id: String) {
    s.routines.bot.text = id.clone();
    if let Some(bot) = s.team.bots.as_ref().and_then(|bots| bots.iter().find(|bot| bot.id == id)) {
        if let Some(harness) = &bot.harness_id { s.routines.harness.text = harness.clone(); }
    }
}
fn set_routine_room(s: &mut State, id: String) { s.routines.room.text = id; }

fn stepper(s: &State, key: &str, value: &str, min: i32, max: i32, step: i32, set: fn(&mut State,String)) -> El {
    let t=&s.theme;
    let number=value.parse::<i32>().unwrap_or(min);
    let mut r=row().key(format!("routine-stepper-{key}")).h(32.0).gap(4.0).center_y().fill(t.hover()).radius(8.0).px(4.0);
    for (delta,glyph,label) in [(-step,icons::CHEVRON_LEFT,"Previous"),(step,icons::CHEVRON_RIGHT,"Next")] {
        let target=if delta<0 {(number+delta).max(min)} else {(number+delta).min(max)};
        r=r.child(icon_button(format!("routine-{key}-{label}"),glyph,label,t.muted,t).size(24.0,24.0).on_press(move |s: &mut State|set(s,format!("{target:02}"))));
        if delta<0 { r=r.child(text(format!("{value:0>2}")).font(theme::small()).color(t.text).w(30.0).justify_center()); }
    }
    r
}

/// One of the server's actual choices, not a spelling that the route may reject later.
fn choices(s: &State, key: &str, current: &str, values: Vec<(String,String)>, set: fn(&mut State,String)) -> El {
    let t=&s.theme;
    let mut row_=row().key(format!("routine-choice-{key}")).w_full().gap(5.0).wrap();
    for (id,label) in values {
        let selected=id==current;
        row_=row_.child(row().key(format!("routine-{key}-{id}")).h(30.0).px(8.0).radius(8.0).center_y().role("button").label(label.clone()).focusable(true).fill(if selected {t.accent.alpha(0.14)} else {Color::TRANSPARENT}).hover(t.hover()).on_press(move |s: &mut State|set(s,id.clone())).child(text(label).font(theme::label()).color(if selected {t.accent} else {t.text_2})));
    }
    row_
}

fn heartbeat_card(s: &State, beat: &Routine) -> El {
    let t=&s.theme;
    let id=beat["id"].as_str().unwrap_or("").to_string();
    let name=beat["name"].as_str().unwrap_or("Agent heartbeat").to_string();
    let cancelled=beat["cancelledAt"].is_number();
    let interval=awui_view::words::format_span(beat["intervalMs"].as_f64().unwrap_or(0.0));
    crate::github_ui::card(t,&format!("heartbeat-{id}"),vec![
        col().w_full().px(12.0).py(9.0).gap(4.0)
        .child(row().w_full().gap(8.0).center_y().child(text(name.clone()).font(theme::heading()).color(t.text).truncate().grow(1.0).min_w(0.0)).child(text(if cancelled{"cancelled".into()}else{format!("every {interval}")}).font(theme::label()).color(if cancelled{t.muted}else{t.accent})))
        .child(text("Scheduled by an agent").font(theme::label()).color(t.muted))
        .child(if cancelled {el()} else {crate::github_ui::button(s,&format!("heartbeat-cancel-{id}"),"Cancel",rune_kit::ButtonVariant::Ghost,{let id=id.clone();move |s: &mut State|cancel_heartbeat(s,id.clone())}).max_w(110.0)})
    ])
}


fn create_card(s: &State) -> El {
    let draft=&s.routines;
    let t=&s.theme;
    if !draft.creating { return row().key("routine-add").w_full().h(36.0).px(10.0).radius(10.0).center_y().role("button").label("New routine").focusable(true).fill(t.hover()).hover(t.active()).on_press(|s: &mut State| s.routines.creating=true).child(icon_button("routine-add-glyph",icons::PLUS,"New routine",t.accent,t).size(26.0,26.0)).child(text("New routine").font(theme::heading()).color(t.text)); }
    if draft.hour.text.is_empty() { return col(); }
    let mut form=crate::github_ui::card(t,"routine-new",vec![]);
    form=form.child(col().w_full().px(14.0).py(12.0).gap(10.0)
        .child(text("A prompt on a cadence").font(theme::heading()).color(t.text))
        .child(field(s,"name","Name","Morning review",&draft.name,|draft|&mut draft.name,false))
        .child(field(s,"prompt","Prompt","Review yesterday's changes and report what the checks prove.",&draft.prompt,|draft|&mut draft.prompt,true))
        .child(col().w_full().gap(5.0).child(text("Harness").font(theme::label()).color(t.muted)).child(choices(s,"harness",&draft.harness.text,s.team.harnesses.iter().filter(|harness|harness.available).map(|harness|(harness.id.clone(),harness.display_name.clone())).collect(),set_routine_harness)))
        .child(col().w_full().gap(5.0).child(text("Project").font(theme::label()).color(t.muted)).child(choices(s,"workspace",&draft.workspace.text,s.routines.projects.clone(),set_routine_workspace)))
    );
    let mut kinds=row().w_full().gap(4.0);
    for kind in ["daily","weekdays","weekly","hourly","cron","once"] {
        let chosen=draft.kind==kind;
        kinds=kinds.child(row().key(format!("routine-kind-{kind}")).h(30.0).px(8.0).radius(8.0).center_y().role("button").label(kind).focusable(true).fill(if chosen {t.accent.alpha(0.14)} else {Color::TRANSPARENT}).hover(t.hover()).on_press(move |s: &mut State|s.routines.kind=kind.into()).child(text(kind).font(theme::label()).color(if chosen {t.accent} else {t.text_2})));
    }
    form=form.child(col().w_full().px(14.0).pb(10.0).gap(4.0).child(text("Cadence").font(theme::label()).color(t.muted)).child(kinds));
    if draft.kind=="cron" {form=form.child(field(s,"cron","Cron expression","0 9 * * 1-5",&draft.cron,|draft|&mut draft.cron,false).px(14.0).pb(10.0));}
    else if draft.kind=="once" {form=form.child(field(s,"once","Epoch milliseconds","1800000000000",&draft.once,|draft|&mut draft.once,false).px(14.0).pb(10.0));}
    else {
        let mut row_=row().w_full().gap(10.0).px(14.0).pb(10.0);
        row_ = row_.child(text("Hour").font(theme::label()).color(t.muted).center_y()).child(stepper(s,"hour",&draft.hour.text,0,23,1,|s,value| s.routines.hour.text = value));
        row_ = row_.child(text("Minute").font(theme::label()).color(t.muted).center_y()).child(stepper(s,"minute",&draft.minute.text,0,59,5,|s,value| s.routines.minute.text = value));
        if draft.kind=="hourly" { row_ = row_.child(text("every hour").font(theme::label()).color(t.muted).center_y()); }
        if draft.kind=="weekly" { row_=row_.child(choices(s,"weekday",&draft.weekday.text,["Sunday","Monday","Tuesday","Wednesday","Thursday","Friday","Saturday"].into_iter().enumerate().map(|(i,day)|(i.to_string(),day.into())).collect(),|s,value|s.routines.weekday.text=value)); }
        form=form.child(row_);
    }
    form=form.child(col().w_full().px(14.0).pb(12.0).gap(10.0)
        .child(col().w_full().gap(5.0).child(text("Run as a bot").font(theme::label()).color(t.muted)).child(choices(s,"bot",&draft.bot.text,std::iter::once((String::new(),"No bot".into())).chain(s.team.bots.clone().unwrap_or_default().into_iter().map(|bot|(bot.id,bot.name))).collect(),set_routine_bot)))
        .child(col().w_full().gap(5.0).child(text("Post into a room").font(theme::label()).color(t.muted)).child(choices(s,"room",&draft.room.text,std::iter::once((String::new(),"Open a chat".into())).chain(s.team.rooms.clone().unwrap_or_default().into_iter().filter(|room|!room.archived).map(|room|(room.id,room.name))).collect(),set_routine_room)))
        .child(field(s,"precheck","Precheck (optional)","A command that may skip a due run",&draft.precheck,|draft|&mut draft.precheck,false))
        .child(field(s,"timezone","Timezone (optional)","Europe/Berlin; empty uses the server's default",&draft.timezone,|draft|&mut draft.timezone,false))
        .child(row().w_full().gap(8.0).child(el().grow(1.0)).child(crate::github_ui::button(s,"routine-cancel","Cancel",rune_kit::ButtonVariant::Ghost,|s: &mut State|s.routines.creating=false)).child(crate::github_ui::button(s,"routine-create","Create routine",rune_kit::ButtonVariant::Contrast,create).opacity(if draft.busy {0.45}else{1.0})))
    );
    form
}

pub fn dialog(s: &State, window: (f32,f32))->El {
    let t=&s.theme;
    let mut body=col().key("routines-body").w_full().px(18.0).pb(18.0).gap(10.0);
    if let Some(error)=&s.routines.error {body=body.child(text(error.clone()).font(theme::small()).color(t.danger).wrap());}
    match &s.routines.list {
        None=>body=body.child(text("Loading routines…").font(theme::small()).color(t.muted).py(12.0)),
        Some(list) if list.is_empty()=>body=body.child(text("No routines yet.").font(theme::small()).color(t.muted).py(6.0)),
        Some(list)=>for (index,routine) in list.iter().enumerate(){body=body.child(self::routine(s,routine,index));},
    }
    if !s.routines.heartbeats.is_empty() {
        body=body.child(text("Agent heartbeats").font(theme::heading()).color(t.text).pt(8.0));
        for beat in s.routines.heartbeats.clone() {body=body.child(heartbeat_card(s,&beat));}
    }
    body=body.child(create_card(s));
    body=body.child(text("Runs are owned by the server, with no window open. Webhook configuration is not shown in this native first pass.").font(theme::label()).color(t.muted).wrap());
    let card=col().key("routines").w((window.0-64.0).clamp(340.0,720.0)).max_h(window.1-64.0).radius(16.0).clip_rounded(16.0).fill(t.card()).border(1.0,t.hairline_strong()).shadow(16.0,48.0,Color::p3(0.0,0.0,0.0).alpha(0.45)).on_escape(|s: &mut State,_tx: &mut rune::Tx|s.routines.open=false).transition(Transition::scale(0.98).combined(Transition::opacity())).transition_motion(theme::SPRING_ANIM,theme::LEAVE)
        .child(row().w_full().h(52.0).px(18.0).center_y().child(text("Routines").font(theme::title()).color(t.text)).child(el().grow(1.0)).child(icon_button("routines-refresh",icons::REFRESH,"Refresh routines",t.muted,t).on_press(refresh)).child(icon_button("routines-close",icons::X,"Close routines",t.muted,t).on_press(|s: &mut State|s.routines.open=false)))
        .child(col().key("routines-scroll").w_full().max_h((window.1-116.0).max(180.0)).scroll(rune::ScrollSpec{stick_bottom:false}).child(body));
    col().key("routines-scrim").absolute(0.0,0.0).w(window.0).h(window.1).center().fill(Color::p3(0.0,0.0,0.0).alpha(0.30)).on_press(|s: &mut State|s.routines.open=false).child(card)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn enabling_keeps_the_schedule_and_reverses_only_the_flag() {
        let routine=&samples()[0];
        let enabled=routine_toggle(routine);
        assert_eq!(enabled["enabled"],false);
        assert_eq!(enabled["cadence"],routine["cadence"]);
        assert_eq!(enabled["prompt"],routine["prompt"]);
        assert_eq!(enabled["hook"],routine["hook"]);
    }

    #[test]
    #[test]
    fn draft_keeps_cadence_and_bot_harness() {
        let mut state=State::new();
        open(&mut state);
        state.team=crate::team_ui::TeamState::sample();
        state.base=Some("http://127.0.0.1:9".into());
        state.routines.name.text="Morning review".into(); state.routines.prompt.text="Check".into();
        state.routines.bot.text="atlas".into(); state.routines.room.text="release".into();
        state.routines.projects=vec![("w".into(),"awui".into())];
        let draft=routine_draft(&state).unwrap();
        assert_eq!(draft["harnessId"],"pi"); assert_eq!(draft["cadence"]["kind"],"daily"); assert_eq!(draft["botId"],"atlas");
        state.routines.bot.text="scout".into();
        assert!(routine_draft(&state).unwrap_err().contains("runs on claude"));
    }

    fn fixtures_have_a_weekly_and_a_daily_schedule() {
        assert_eq!(samples().len(),2);
        let cadence:RoutineCadence=serde_json::from_value(samples()[1]["cadence"].clone()).unwrap();
        assert_eq!(cadence_label(&cadence,""),"Fridays at 17:30");
    }
}
