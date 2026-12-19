//! Runtime proof for CHAT-07a slice 2: a call that watched a background job
//! shows its flat card in its body, and the context panel's job row opens the
//! full card — tally once, meter with its red cap, bars, spark and grid
//! (`JobCard.tsx`, the fake harness's `bgjob` widget in protocol shape).

use rune::Runtime;

use crate::State;

fn by_key<'a>(elements: &'a [rune::ElementInfo], key: &str) -> &'a rune::ElementInfo {
    elements.iter().find(|e| e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("{key} is drawn"))
}

fn any_key(elements: &[rune::ElementInfo], key: &str) -> bool {
    elements.iter().any(|e| e.key.as_deref() == Some(key))
}

/// The fake harness's bgjob chat, normalized as the server hands it to clients:
/// a bash that backgrounded the suite, a wait that watched it to 11 passed / 1 failed.
fn record() -> String {
    let cells: Vec<serde_json::Value> = (0..12).map(|i| {
        if i == 2 {
            serde_json::json!({"label":"3","text":"✘","tone":"error"})
        } else {
            serde_json::json!({"label":(i + 1).to_string(),"text":"✓","tone":"success"})
        }
    }).collect();
    let job = |status: &str, passed: u32, failed: u32, duration: Option<u32>| {
        serde_json::json!({
            "id": "bg_1", "kind": "shell", "status": status,
            "label": "npm run test:e2e:fast", "title": "Running the e2e suite",
            "startedAt": 1796703001000_u64, "durationMs": duration,
            "widget": {
                "title": "e2e fast · 12 tests",
                "stage": format!("{passed} passed, {failed} failed"),
                "headline": {"text": passed.to_string(), "label": "passed"},
                "blocks": [
                    {"kind":"meter","label":"tests done","value":(passed + failed) as f64 / 12.0,"text":format!("{}/12", passed + failed),"tone": if failed > 0 { "warning" } else { "success" }},
                    {"kind":"stat","items":[{"label":"passed","text":passed.to_string(),"tone":"success"},{"label":"failed","text":failed.to_string(),"tone": if failed > 0 { "error" } else { "muted" }}]},
                    {"kind":"bars","label":"shards","items":[{"label":"unit","value":3,"text":"3"},{"label":"e2e","value":passed + failed,"text":(passed + failed).to_string()}]},
                    {"kind":"spark","label":"per min","values":[2,5,9,12],"last":"12"},
                    {"kind":"grid","label":"tests","items":cells},
                ],
            },
        })
    };
    serde_json::json!({
        "items": [
            {"kind":"user","id":"u1","text":"bgjob","at":1796703001000_u64},
            {"kind":"tool","id":"call-bash","name":"bash","category":"command","args":"{\"command\":\"npm run test:e2e:fast\"}","status":"done","output":"Backgrounded as job bg_1.","truncated":false,"summary":"","paths":[],"at":1796703001100_u64,"endedAt":1796703001200_u64,"jobs":[job("running", 3, 1, None)]},
            {"kind":"tool","id":"call-wait","name":"wait","category":"command","args":"{\"i\":\"Waiting for the suite\"}","status":"done","output":"Job bg_1 completed","truncated":false,"summary":"","paths":[],"at":1796703001300_u64,"endedAt":1796703005200_u64,"jobs":[job("done", 11, 1, Some(4200))]},
            {"kind":"assistant","id":"a1","text":"Echo: bgjob","streaming":false,"at":1796703005300_u64},
        ],
        "pending": [], "status": "idle", "title": "bgjob",
    }).to_string()
}

fn state() -> State {
    let mut s = State::new();
    s.prefs = crate::prefs::Prefs::memory();
    s.load_record(&record());
    for turn in &s.turns {
        if let Some(process) = &turn.process {
            s.open.insert(format!("proc-{}", process.id));
        }
    }
    s.open.insert("call-call-wait".to_string());
    s
}

#[test]
fn a_wait_shows_its_job_flat_in_its_body() {
    let mut rt = Runtime::new(state(), crate::view, (1280.0, 1800.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(0.0);
    let elements = rt.elements();
    // The head alone, flat: title, the counted tally once, no id chip, no meter, no command.
    assert!(any_key(&elements, "job-title"), "job-title is drawn");
    assert_eq!(by_key(&elements, "job-title").text.as_deref(), Some("Running the e2e suite"));
    assert_eq!(by_key(&elements, "job-tally-text").text.as_deref(), Some("11"));
    assert!(elements.iter().any(|e| e.text.as_deref() == Some("failed")), "the tally's failed word is the second part");
    assert!(!any_key(&elements, "job-id"), "a flat card hides its id chip");
    assert!(!any_key(&elements, "job-meter-track"), "a flat card repeats no bar");
    assert!(!any_key(&elements, "job-command"), "a flat card shows no command line");
    assert_eq!(by_key(&elements, "job-time").text.as_deref(), Some("4s"), "the flat head keeps its clock");
    assert!(!any_key(&elements, "job-widget"), "a flat card shows no widget");
    // The wait's own output is not repeated under its jobs.
    assert!(!elements.iter().any(|e| e.text.as_deref() == Some("Job bg_1 completed")), "the body is the jobs, not the output echo");
}

#[test]
fn the_context_job_row_opens_the_full_card() {
    let mut s = state();
    // Close the wait in the thread: its flat card would stand in for these keys.
    s.open.remove("call-call-wait");
    s.ctx_open = true;
    // Jobs start folded (web DEFAULT_OPEN); this person's saved fold stands open.
    s.prefs.set_value("context.folds", serde_json::json!({"jobs": true}));
    s.open.insert("ctx-job-bg_1".to_string());
    let mut rt = Runtime::new(s, crate::view, (1280.0, 1800.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(0.0);
    let elements = rt.elements();
    // One row per job, though two calls reported this one (bash, then wait).
    assert!(any_key(&elements, "job-entry-0"), "the job's one entry is drawn");
    assert!(!any_key(&elements, "job-entry-1"), "the older report is not a second row");
    // Full: id chip, command under the title, clock from its stated duration.
    assert!(any_key(&elements, "job-id"), "the full card shows its id");
    assert_eq!(by_key(&elements, "job-command-label").text.as_deref(), Some("npm run test:e2e:fast"));
    assert!(!any_key(&elements, "job-time"), "the panel row above already carries the duration");
    // One text column: mark in the gutter, then tally, command and meter on the same left edge,
    // and the id chip inside the card's right inset.
    let tally = by_key(&elements, "job-tally");
    let command_row = by_key(&elements, "job-command");
    let meter = by_key(&elements, "job-meter-track");
    // The web's 22 px progress column: head text, command line and meter all start there
    // (the command's own "$" glyph sits inside its 22 px, before its label).
    assert!((tally.rect[0] - meter.rect[0]).abs() <= 1.5, "tally starts on the meter column: tally {} meter {}", tally.rect[0], meter.rect[0]);
    assert!((tally.rect[0] - (command_row.rect[0] + 22.0)).abs() <= 1.5, "tally starts on the command column: tally {} command {}", tally.rect[0], command_row.rect[0] + 22.0);
    let chip = by_key(&elements, "job-id");
    let card = by_key(&elements, "job-card");
    assert!(chip.rect[0] + chip.rect[2] <= card.rect[0] + card.rect[2] - 11.0, "id chip inside the right inset: chip right {} card right {}", chip.rect[0] + chip.rect[2], card.rect[0] + card.rect[2]);
    // Counted: the tally says the counts once — no stat pills, no stage sentence under it.
    assert!(any_key(&elements, "job-tally"), "the tally is in the head");
    assert!(!any_key(&elements, "job-stat-0"), "the counted stat pills are not drawn again");
    assert!(!any_key(&elements, "job-stage"), "the counted stage is not drawn again");
    // The meter: full share, failed cap in danger after the ok fill, its own words.
    let track = by_key(&elements, "job-meter-track");
    assert_eq!(track.role, "progressbar");
    assert_eq!(track.label.as_deref(), Some("tests done: 100%"));
    let fill = by_key(&elements, "job-track-fill");
    let fail = by_key(&elements, "job-track-fail");
    assert_eq!(fill.fill, rt.state.theme.ok);
    assert_eq!(fail.fill, rt.state.theme.danger);
    assert!(fill.rect[0] < fail.rect[0], "the failed cap sits at the fill's end");
    assert!((fail.rect[2]).abs() >= 8.0, "the cap keeps its minimum width");
    // Bars, spark and grid all draw; twelve cells, the third in danger.
    assert_eq!(by_key(&elements, "job-bar-label").text.as_deref(), Some("unit"));
    assert_eq!(by_key(&elements, "job-spark-last").text.as_deref(), Some("12"));
    assert_eq!(by_key(&elements, "job-spark-bar-3").fill, rt.state.theme.accent);
    assert_eq!(by_key(&elements, "job-cell-2").fill, rt.state.theme.danger);
    assert_eq!(by_key(&elements, "job-cell-0").fill, rt.state.theme.ok);
    assert!(any_key(&elements, "job-cell-11"), "all twelve cells draw");
    // The widget sits on the card's 22 px progress column, its labels aligned with the command.
    let widget = by_key(&elements, "job-widget");
    assert!((widget.rect[0] - command_row.rect[0]).abs() <= 1.0, "widget and command share their column");
    assert!(widget.rect[1] >= command_row.rect[1] + command_row.rect[3] - 1.0, "the widget follows the command");
}

#[test]
fn a_full_card_keeps_its_columns_at_phone_width() {
    let mut s = state();
    s.open.remove("call-call-wait");
    s.ctx_sheet = true;
    s.prefs.set_value("context.folds", serde_json::json!({"jobs": true}));
    s.open.insert("ctx-job-bg_1".to_string());
    let mut rt = Runtime::new(s, crate::view, (390.0, 1800.0), rune::Env::new(true, 1.0));
    rt.frame(0.0);
    rt.frame(0.0);
    let elements = rt.elements();
    assert!(any_key(&elements, "job-card"), "the full card draws at 390");
    for element in elements.iter().filter(|e| e.key.as_deref().is_some_and(|k| k.starts_with("job-"))) {
        assert!(element.rect[0] + element.rect[2] <= 392.0, "no job element overflows 390: {:?} {:?}", element.key, element.rect);
        assert!(element.rect[0] >= 0.0, "no job element starts off-screen: {:?} {:?}", element.key, element.rect);
    }
    // The same one text column at 390: tally, command and meter share their left edge,
    // and the id chip stays inside the card's right inset.
    let tally = by_key(&elements, "job-tally");
    let command_row = by_key(&elements, "job-command");
    let meter = by_key(&elements, "job-meter-track");
    assert!((tally.rect[0] - meter.rect[0]).abs() <= 1.5, "tally starts on the meter column at 390: tally {} meter {}", tally.rect[0], meter.rect[0]);
    assert!((tally.rect[0] - (command_row.rect[0] + 22.0)).abs() <= 1.5, "tally starts on the command column at 390");
    let chip = by_key(&elements, "job-id");
    let card = by_key(&elements, "job-card");
    assert!(chip.rect[0] + chip.rect[2] <= card.rect[0] + card.rect[2] - 11.0, "id chip inside the right inset at 390");
}
