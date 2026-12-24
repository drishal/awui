//! The whole-chat seed as Continue on carries it across a link.
//! `awui-link` owns the wire shape and `awui-harness` owns the portable seed, so this module is the
//! one conversion between them; neither crate depends on the other.
use awui_harness::handoff::{fold_seed, Seed, SeedStep, SeedTurn};
use awui_link::protocol::{SeedStep as WireStep, SeedTurn as WireTurn, WholeSeed, MAX_SEED_BYTES};

fn status_name(status: Option<&str>) -> Option<&'static str> {
    match status { Some("stopped") => Some("stopped"), Some("failed") => Some("failed"), Some("running") => Some("running"), _ => None }
}

/// The harness seed as the portable wire shape, keeping the source's display name and project for a record.
pub(crate) fn from_seed(seed: &Seed, from: &str, project: &str) -> WholeSeed {
    WholeSeed {
        from: from.to_string(),
        project: project.to_string(),
        title: seed.title.clone(),
        todos: seed.todos.clone(),
        summary: seed.summary.clone(),
        count: seed.turns.len(),
        turns: seed.turns.iter().map(|turn| WireTurn {
            prompt: turn.prompt.clone(),
            images: turn.images.clone(),
            steps: turn.steps.iter().map(|step| match step {
                SeedStep::Text { text, thinking } => WireStep::Text { text: text.clone(), thinking: thinking.clone() },
                SeedStep::Steer(text) => WireStep::Steer { text: text.clone() },
                SeedStep::Tool { name, summary, output, diff, status } => WireStep::Tool { name: name.clone(), summary: summary.clone(), output: output.clone(), diff: diff.clone(), status: status_name(*status).map(str::to_string) },
            }).collect(),
        }).collect(),
    }
}

/// The validated wire seed as the harness seed a target seeds or records from.
pub(crate) fn into_seed(wire: &WholeSeed) -> Seed {
    Seed {
        title: wire.title.clone(),
        todos: wire.todos.clone(),
        summary: wire.summary.clone(),
        count: wire.count,
        turns: wire.turns.iter().map(|turn| SeedTurn {
            prompt: turn.prompt.clone(),
            images: turn.images.clone(),
            steps: turn.steps.iter().map(|step| match step {
                WireStep::Text { text, thinking } => SeedStep::Text { text: text.clone(), thinking: thinking.clone() },
                WireStep::Steer { text } => SeedStep::Steer(text.clone()),
                WireStep::Tool { name, summary, output, diff, status } => SeedStep::Tool { name: name.clone(), summary: summary.clone(), output: output.clone(), diff: diff.clone(), status: status_name(status.as_deref()) },
            }).collect(),
        }).collect(),
    }
}

fn clip_text(text: &mut String, limit: usize) {
    if text.chars().count() <= limit { return; }
    let mut kept: String = text.chars().take(limit).collect();
    kept.push_str("\n[… cut to fit the link frame]");
    *text = kept;
}

/// Fit a whole seed into one link frame's seed budget: the oldest turns fold into the one-line
/// summary first, then the oldest pictures are dropped with a note, and only a huge last turn is cut.
pub(crate) fn fit(seed: Seed, from: &str, project: &str) -> WholeSeed {
    // The fold dropped turns word for word; the continued chat's agent reads them with handoff_read.
    let note = "\nThe turns folded here can be read in full with the handoff_read tool, by their numbers.";
    let folded = fold_seed(&seed, |candidate| {
        let mut wire = from_seed(candidate, from, project);
        if let Some(summary) = wire.summary.as_mut() { summary.push_str(note); }
        wire.encoded_bytes() <= MAX_SEED_BYTES
    });
    let mut wire = from_seed(&folded, from, project);
    if let Some(summary) = wire.summary.as_mut() { summary.push_str(note); }
    for index in 0..wire.turns.len() {
        if wire.encoded_bytes() <= MAX_SEED_BYTES { break; }
        let turn = &mut wire.turns[index];
        let count = turn.images.len();
        if count == 0 { continue; }
        turn.images.clear();
        turn.prompt.push_str(&format!("\n[{count} image{} sent with this message could not be carried over]", if count == 1 { "" } else { "s" }));
    }
    // A single turn can still exceed the budget when its prompt or calls are very large: cut the
    // longest text in half until the encoded seed fits, keeping the first and latest words.
    while wire.encoded_bytes() > MAX_SEED_BYTES {
        let sizes = wire_text_lengths(&wire);
        let longest = sizes.into_iter().max_by_key(|(_, length)| *length).map(|(slot, _)| slot);
        let Some(longest) = longest else { break };
        let cut = |text: &mut String| clip_text(text, text.chars().count() / 2);
        match longest {
            0 => { if let Some(title) = wire.title.as_mut() { cut(title); } },
            1 => { if let Some(summary) = wire.summary.as_mut() { cut(summary); } },
            other => cut_wire_slot(&mut wire, other, cut),
        }
    }
    wire
}

/// The character length of every text field in a wire seed, tagged by a compact slot index.
fn wire_text_lengths(wire: &WholeSeed) -> Vec<(usize, usize)> {
    let mut out = vec![(0, wire.title.as_ref().map_or(0, |text| text.chars().count())), (1, wire.summary.as_ref().map_or(0, |text| text.chars().count()))];
    let mut slot = 2usize;
    for turn in &wire.turns {
        out.push((slot, turn.prompt.chars().count()));
        slot += 1;
        for step in &turn.steps {
            let length = match step {
                WireStep::Text { text, thinking } => text.chars().count() + thinking.chars().count(),
                WireStep::Steer { text } => text.chars().count(),
                WireStep::Tool { name, summary, output, diff, .. } => name.chars().count() + summary.chars().count() + output.chars().count() + diff.chars().count(),
            };
            out.push((slot, length));
            slot += 1;
        }
    }
    out
}

fn cut_wire_slot(wire: &mut WholeSeed, slot: usize, cut: impl Fn(&mut String)) {
    let mut current = 2usize;
    for turn in &mut wire.turns {
        if current == slot { cut(&mut turn.prompt); return; }
        current += 1;
        for step in &mut turn.steps {
            if current != slot { current += 1; continue; }
            match step {
                WireStep::Text { text, thinking } => {
                    if text.chars().count() >= thinking.chars().count() { cut(text); } else { cut(thinking); }
                },
                WireStep::Steer { text } => cut(text),
                WireStep::Tool { name, summary, output, diff, .. } => {
                    let lengths = [(0, output.chars().count()), (1, diff.chars().count()), (2, summary.chars().count()), (3, name.chars().count())];
                    let longest = lengths.into_iter().max_by_key(|(_, length)| *length).map_or(0, |(which, _)| which);
                    match longest { 0 => cut(output), 1 => cut(diff), 2 => cut(summary), _ => cut(name) }
                },
            }
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_wire_seed_round_trips_steps_and_folds_to_fit() {
        let seed = Seed {
            title: Some("Work".into()), todos: vec![json!({"text":"todo","status":"pending"})], summary: None, count: 1,
            turns: vec![SeedTurn {
                prompt: "hello".into(), images: Vec::new(),
                steps: vec![SeedStep::Text { text: "answer".into(), thinking: "think".into() }, SeedStep::Steer("note".into()), SeedStep::Tool { name: "read".into(), summary: "a file".into(), output: "out".into(), diff: "+line".into(), status: Some("stopped") }],
            }],
        };
        let wire = from_seed(&seed, "Fake", "proj");
        assert_eq!(wire.encoded_bytes(), serde_json::to_vec(&wire).unwrap().len());
        let back = into_seed(&wire);
        assert_eq!(back.title, seed.title);
        assert_eq!(back.turns[0].prompt, "hello");
        assert_eq!(back.turns[0].steps.len(), 3);
        assert!(matches!(back.turns[0].steps[2], SeedStep::Tool { ref status, .. } if *status == Some("stopped")));
        let big = Seed {
            title: None, todos: vec![], summary: None, count: 4,
            turns: (0..4).map(|index| SeedTurn { prompt: format!("turn {index} {}", "x".repeat(300_000)), images: Vec::new(), steps: Vec::new() }).collect(),
        };
        let fitted = fit(big, "Fake", "proj");
        assert!(fitted.encoded_bytes() <= MAX_SEED_BYTES);
        assert_eq!(fitted.count, fitted.turns.len());
        fitted.validate().expect("a fitted seed passes the receiver's checks");
        assert!(fitted.count >= 2, "the first and latest turns stay word for word");
        assert!(fitted.summary.as_deref().is_some_and(|summary| summary.contains("turn 1")));
        assert!(fitted.summary.as_deref().is_some_and(|summary| summary.contains("handoff_read")), "the fold note names handoff_read");
    }
}
