//! The starter team a fresh Team view can make in one operation, ported from
//! `src/web/starter-team.ts`. A chief on the read-only Awui surface leads up to three specialists
//! on editing harnesses. Seat selection and bot request bodies are pure. Undo failures are collected
//! without blocking later writes; HTTP calls and device-local creation records stay outside the crate.

use awui_client::HarnessStatus;
use serde::{Deserialize, Serialize};

/// The room the template makes.
pub const STARTER_ROOM_NAME: &str = "Team";
/// The chief's name and fixed harness: read-only Awui.
pub const STARTER_CHIEF_NAME: &str = "Chief of staff";
pub const STARTER_CHIEF_HARNESS: &str = "awui";
/// Three specialist seats a person can still keep in their head.
pub const MAX_SPECIALISTS: usize = 3;
/// Role chips in creation order.
pub const SPECIALIST_ROLES: [&str; 3] = ["researcher", "implementer", "critic"];

/// The specialist seat's optional model and permission mode, or the harness defaults.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SpecialistSeat {
    pub role: String,
    pub harness_id: String,
    pub model: Option<String>,
    pub permission_mode: Option<String>,
}

/// Harnesses a specialist may sit on: installed and not read-only Awui.
pub fn editing_harnesses(harnesses: &[HarnessStatus]) -> Vec<HarnessStatus> {
    harnesses.iter().filter(|harness| harness.available && !harness.capabilities.read_only_harness).cloned().collect()
}

/// An implementer on the first editing harness, then a reviewer on an independent second one.
pub fn default_seats(harnesses: &[HarnessStatus]) -> Vec<SpecialistSeat> {
    let editing = editing_harnesses(harnesses);
    let mut seats = Vec::new();
    if let Some(harness) = editing.first() { seats.push(SpecialistSeat { role: "implementer".into(), harness_id: harness.id.clone(), ..Default::default() }); }
    if let Some(harness) = editing.get(1) { seats.push(SpecialistSeat { role: "critic".into(), harness_id: harness.id.clone(), ..Default::default() }); }
    seats
}

/// The first role no existing seat holds, or null when all three are taken.
pub fn next_role(seats: &[SpecialistSeat]) -> Option<String> {
    SPECIALIST_ROLES.into_iter().find(|role| !seats.iter().any(|seat| seat.role == *role)).map(Into::into)
}

/// What the chosen seat may do, using Team's own capability wording.
pub fn seat_words(seat: &SpecialistSeat, harnesses: &[HarnessStatus]) -> Option<String> {
    crate::team::capability_words(harnesses.iter().find(|harness| harness.id == seat.harness_id), seat.permission_mode.as_deref())
}

/// A bot body as creation sends it, including its room handle.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StarterBot {
    pub name: String,
    pub handle: String,
    pub harness_id: String,
    pub model: Option<String>,
    pub permission_mode: Option<String>,
    pub role: String,
    pub instructions: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dispatcher: Option<bool>,
}

/// The chief first, then specialists in their row order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StarterPlan {
    pub bots: Vec<StarterBot>,
    pub room_name: String,
}

const CHIEF_INSTRUCTIONS: &str = "You lead this team: answer the person's request yourself, directly and completely. Delegate a self-contained piece of work when another agent should do it — a different harness or model, parallel work, or a second opinion — with a brief that stands alone, then read the result and say what you kept, changed, or rejected and why. Never hand the whole job over and disappear: the person is talking to you.";

fn role_name(role: &str) -> String {
    match role {
        "researcher" => "Researcher".into(),
        "implementer" => "Implementer".into(),
        "critic" => "Reviewer".into(),
        other => other.into(),
    }
}

fn role_instructions(role: &str) -> String {
    match role {
        "researcher" => "Gather evidence before you conclude: read the available sources, prefer primary ones, and keep notes on what each said. Answer with what you verified, say where it came from, and say plainly when evidence is missing, stale, or conflicting.".into(),
        "implementer" => "Do the work precisely: make the smallest change that satisfies the request, use the project's own tools and checks to verify it, and report exactly what changed and what you verified. If the request is ambiguous or blocked, say what you need instead of guessing.".into(),
        "critic" => "Audit the result as a hostile reviewer: name concrete defects, each with why it matters and, where you can, the fix. Judge the evidence in front of you, never the author's confidence. If it holds up, say so in one line and stop.".into(),
        _ => String::new(),
    }
}

/// What the template creates, in creation order. The chief dispatches to the specialists.
pub fn starter_plan(chief_model: Option<&str>, seats: &[SpecialistSeat]) -> StarterPlan {
    let mut bots = vec![StarterBot { name: STARTER_CHIEF_NAME.into(), handle: crate::room_mentions::handle_from(STARTER_CHIEF_NAME), harness_id: STARTER_CHIEF_HARNESS.into(), model: chief_model.map(Into::into), permission_mode: None, role: "lead".into(), instructions: CHIEF_INSTRUCTIONS.into(), dispatcher: Some(true) }];
    for seat in seats {
        let name = role_name(&seat.role);
        bots.push(StarterBot { handle: crate::room_mentions::handle_from(&name), harness_id: seat.harness_id.clone(), model: seat.model.clone(), permission_mode: seat.permission_mode.clone(), role: seat.role.clone(), instructions: role_instructions(&seat.role), name, dispatcher: None });
    }
    StarterPlan { bots, room_name: STARTER_ROOM_NAME.into() }
}

/// The room and exactly the bots a local starter template created.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StarterCreated {
    pub room_id: String,
    pub bot_ids: Vec<String>,
}

/// What remains undone after the removal writes.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StarterRemoval {
    pub failed_bots: Vec<String>,
    pub room_failed: bool,
}

/// A supplied asynchronous operation for the caller's transport.
pub type StarterIo<'a> = &'a (dyn for<'b> Fn(&'b str) -> Result<bool, String> + 'a);

/// Remove created bots from their room, delete them, then archive the room.
///
/// The caller supplies `members`, `remove`, `delete`, and `archive` callbacks, so no transport or
/// blocking policy is part of this model. A failure is recorded while the other writes continue.
/// When members cannot be read, nothing can safely be taken back.
pub fn remove_starter_team(
    created: &StarterCreated,
    members: &[ValueMember],
    members_failed: bool,
    remove: StarterIo<'_>,
    delete: StarterIo<'_>,
    archive: StarterIo<'_>,
) -> StarterRemoval {
    if members_failed { return StarterRemoval { failed_bots: created.bot_ids.clone(), room_failed: true }; }
    for member in members {
        if member.bot_id.is_empty() || !created.bot_ids.contains(&member.bot_id) { continue; }
        // A refused removal is reported by the later bot delete, not hidden in a second error list.
        let _ = remove(&member.id);
    }
    let mut failed_bots = Vec::new();
    for id in &created.bot_ids {
        if delete(id).is_err() { failed_bots.push(id.clone()); }
    }
    StarterRemoval { failed_bots, room_failed: archive(&created.room_id).is_err() }
}

/// Only the id and bot id of an existing room member are needed to undo the template.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ValueMember {
    pub id: String,
    pub bot_id: String,
}

/// Record which bots a template made, keyed by room id. Device storage is supplied as a JSON map.
pub fn record_starter_team(record: &Value, created: &StarterCreated) -> Value {
    let mut record = record.clone();
    record[created.room_id.clone()] = serde_json::to_value(&created.bot_ids).unwrap_or_else(|_| json!([]));
    record
}

/// The template this room came from here, or null for a user-created room or one from another device.
pub fn starter_team_of(record: &Value, room_id: &str) -> Option<StarterCreated> {
    let bot_ids = record.get(room_id)?.as_array()?.iter().filter_map(|id| id.as_str().map(Into::into)).collect::<Vec<String>>();
    Some(StarterCreated { room_id: room_id.into(), bot_ids })
}

/// Forget this device's record of the template, leaving other rooms' templates intact.
pub fn forget_starter_team(record: &Value, room_id: &str) -> Value {
    let mut record = record.clone();
    if let Some(map) = record.as_object_mut() { map.remove(room_id); }
    record
}

use serde_json::{Value, json};

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn harness(id: &str, available: bool, readonly: bool, modes: bool) -> HarnessStatus {
        HarnessStatus { id: id.into(), display_name: id.into(), base_id: None, available, version: None, version_detail: None, reason: None, warnings: vec![], capabilities: awui_client::HarnessCapabilities { read_only_harness: readonly, supports_permission_mode: modes, ..Default::default() }, overrides: Default::default(), accent: "link".into(), enabled: None, setup_command: None, icon: None }
    }
    fn seat(role: &str) -> SpecialistSeat { SpecialistSeat { role: role.into(), harness_id: "fake".into(), model: None, permission_mode: None } }

    #[test]
    fn suggests_independent_seats_only_on_installed_editors() {
        let awui = harness("awui", true, true, false);
        let fake = harness("fake", true, false, true);
        let other = harness("other", false, false, false);
        let all = [awui.clone(), fake.clone(), other.clone()];
        assert_eq!(editing_harnesses(&all).iter().map(|h| h.id.as_str()).collect::<Vec<_>>(), ["fake"]);
        let all = [awui, fake.clone(), harness("other", true, false, false)];
        assert_eq!(default_seats(&all).iter().map(|s| s.role.as_str()).collect::<Vec<_>>(), ["implementer", "critic"]);
        assert_eq!(default_seats(&[fake]).len(), 1);
        assert_eq!(next_role(&[]).as_deref(), Some("researcher"));
        assert_eq!(next_role(&[seat("implementer")]).as_deref(), Some("researcher"));
        assert_eq!(next_role(&[seat("researcher"), seat("implementer"), seat("critic")]), None);
        assert_eq!(SPECIALIST_ROLES.len(), MAX_SPECIALISTS);
    }

    #[test]
    fn words_mode_capability_and_creates_the_chief_first() {
        let fake = harness("fake", true, false, true);
        let other = harness("other", true, false, false);
        let awui = harness("awui", true, true, false);
        let mut read = seat("implementer");
        read.permission_mode = Some("read-only".into());
        assert_eq!(seat_words(&read, &[fake, other, awui.clone()]).as_deref(), Some("Can edit · Read-only mode"));
        read.permission_mode = None;
        assert_eq!(seat_words(&read, &[awui]).as_deref(), None);
        let mut researcher = seat("researcher");
        researcher.harness_id = "other".into();
        assert_eq!(seat_words(&researcher, &[harness("other", true, false, false)]).as_deref(), Some("Can edit · no permission modes"));
    }

    #[test]
    fn bot_bodies_have_names_roles_and_full_instructions() {
        let plan = starter_plan(Some("fake/echo"), &[]);
        assert_eq!(plan.room_name, "Team");
        assert_eq!(plan.bots.len(), 1);
        assert_eq!(plan.bots[0].harness_id, "awui");
        assert_eq!(plan.bots[0].handle, "chief-of-staff");
        assert_eq!(plan.bots[0].dispatcher, Some(true));
        let seats = [SpecialistSeat { model: Some("fake/echo".into()), permission_mode: Some("acceptEdits".into()), ..seat("implementer") }, seat("critic")];
        let plan = starter_plan(None, &seats);
        assert_eq!(plan.bots.iter().map(|bot| bot.name.as_str()).collect::<Vec<_>>(), [STARTER_CHIEF_NAME, "Implementer", "Reviewer"]);
        assert_eq!(plan.bots.iter().map(|bot| bot.role.as_str()).collect::<Vec<_>>(), ["lead", "implementer", "critic"]);
        assert_eq!(plan.bots.iter().map(|bot| bot.handle.as_str()).collect::<Vec<_>>(), ["chief-of-staff", "implementer", "reviewer"]);
        assert!(plan.bots.iter().all(|bot| bot.instructions.len() > 20));
        assert_eq!(plan.bots[1].permission_mode.as_deref(), Some("acceptEdits"));
    }

    #[test]
    fn undo_leaves_members_before_deleting_then_archives_despite_failures() {
        let calls = RefCell::new(Vec::new());
        let created = StarterCreated { room_id: "room-1".into(), bot_ids: vec!["chief".into(), "reviewer".into(), "user".into()] };
        let members = vec![ValueMember { id: "m-chief".into(), bot_id: "chief".into() }, ValueMember { id: "m-user".into(), bot_id: "user".into() }, ValueMember { id: "m-review".into(), bot_id: "reviewer".into() }];
        let remove = |id: &str| { calls.borrow_mut().push(format!("remove:{id}")); Ok(true) };
        let delete = |id: &str| { calls.borrow_mut().push(format!("delete:{id}")); if id == "reviewer" { Err("refused".into()) } else { Ok(true) } };
        let archive = |id: &str| { calls.borrow_mut().push(format!("archive:{id}")); Ok(true) };
        let result = remove_starter_team(&created, &members, false, &remove, &delete, &archive);
        assert_eq!(result.failed_bots, ["reviewer"]);
        assert!(!result.room_failed);
        assert_eq!(calls.into_inner(), ["remove:m-chief", "remove:m-user", "remove:m-review", "delete:chief", "delete:reviewer", "delete:user", "archive:room-1"]);
        assert_eq!(remove_starter_team(&created, &[], true, &|_| Ok(true), &|_| Ok(true), &|_| Ok(true)).failed_bots, created.bot_ids);
    }

    #[test]
    fn local_template_records_round_trip_without_touching_others() {
        let created = StarterCreated { room_id: "r1".into(), bot_ids: vec!["a".into(), "b".into()] };
        let record = record_starter_team(&json!({"r2":["c"]}), &created);
        assert_eq!(starter_team_of(&record, "r1"), Some(created));
        assert_eq!(starter_team_of(&record, "missing"), None);
        assert_eq!(forget_starter_team(&record, "r1"), json!({"r2":["c"]}));
    }
}
