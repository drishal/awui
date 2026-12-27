//! Headless frame-time benchmark for the heavy case: 700 sidebar rows and a 40-turn transcript.
//! Run with: cargo test --profile fast perf_heavy -- --ignored --nocapture (`AWUI_BENCH_TURNS=1500` for a very long chat).

use super::*;

/// Frames measured per phase; a profiler that slows every call wants a handful.
fn frames() -> usize { std::env::var("AWUI_BENCH_FRAMES").ok().and_then(|frames| frames.parse().ok()).unwrap_or(240) }
fn turns() -> usize { std::env::var("AWUI_BENCH_TURNS").ok().and_then(|turns| turns.parse().ok()).unwrap_or(40) }
const SESSIONS: usize = 700;

fn bench_record() -> String {
    let mut items = Vec::new();
    for i in 0..turns() {
        let (prompt, answer) = feed::turn_source(i);
        let at = 1_700_000_000_000u64 + (i as u64) * 10_000;
        items.push(serde_json::json!({
            "kind": "user", "id": format!("u{i}"), "text": prompt, "at": at
        }));
        items.push(serde_json::json!({
            "kind": "tool", "id": format!("t{i}"), "name": "read", "category": "read",
            "status": "done", "args": "{}", "summary": "src/cache.ts", "paths": ["src/cache.ts"], "truncated": false,
            "output": "export const key = 42;", "at": at + 100, "endedAt": at + 900
        }));
        items.push(serde_json::json!({
            "kind": "assistant", "id": format!("a{i}"), "text": answer, "thinking": "",
            "streaming": false, "model": "sonnet-5", "at": at + 1000, "endedAt": at + 5000
        }));
    }
    serde_json::json!({
        "chatId": "bench-chat", "sessionId": "fake:bench-chat", "harnessId": "fake",
        "status": "idle", "title": "Benchmark chat",
        "workspace": {"id": "ws", "path": "/workspace/demo", "name": "demo"},
        "capabilities": {}, "items": items, "pending": [],
        "config": {"model": "sonnet-5", "models": [{"key":"sonnet-5","id":"sonnet-5","name":"Sonnet 5"}], "permissionModes": [], "thinkingLevels": []}
    }).to_string()
}

fn heavy_state(unified: bool) -> State {
    let mut s = State::new();
    s.prefs = prefs::Prefs::memory();
    s.prefs.set_flag("unifiedNavigation", unified);
    s.prefs.set_flag("unifiedSessions", unified);
    s.sidebar_pref = Some(true);
    s.player.no_stream = true;
    s.theme = theme::Theme::dark();
    s.kit = kit_for(&s.theme);
    *s.sessions = inbox::demo_overview(&feed::inbox(SESSIONS), wall_ms());
    let record = bench_record();
    s.load_record(&record);
    s.session = Some(session::Session::recorded("http://127.0.0.1:9", "bench-chat", serde_json::from_str(&record).unwrap()));
    s.harnesses = vec![harness_fixture(true, "fake", "Fake")];
    s.apply_listing(&s.sessions.clone());
    unified_sidebar::refresh_places(&mut s, 0.0);
    s
}

fn pct(sorted: &[f64], q: f64) -> f64 {
    if sorted.is_empty() { return 0.0; }
    sorted[(((sorted.len() - 1) as f64) * q).round() as usize]
}

fn report(label: &str, mut times: Vec<f64>) {
    times.sort_by(f64::total_cmp);
    let sum: f64 = times.iter().sum();
    println!(
        "{label}: n={} p50={:.3}ms p95={:.3}ms p99={:.3}ms max={:.3}ms avg={:.3}ms",
        times.len(), pct(&times, 0.50), pct(&times, 0.95), pct(&times, 0.99), times.last().copied().unwrap_or(0.0), sum / times.len() as f64
    );
}

fn measure(label: &str, unified: bool) {
    let s = heavy_state(unified);
    // Settle the initial mount.
    let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    rt.poll = Some(poll);
    for _ in 0..120 { rt.frame(1.0 / 144.0); }

    // Phase 1: steady frames, no state change (poll + motion + paint).
    let dt = 1.0 / 144.0;
    let mut steady = Vec::with_capacity(frames());
    for _ in 0..frames() {
        let t0 = std::time::Instant::now();
        rt.frame(dt);
        steady.push(t0.elapsed().as_secs_f64() * 1000.0);
    }
    report(&format!("{label} steady"), steady);

    // Phase 2: full view rebuild + layout + paint every frame.
    let mut rebuilt = Vec::with_capacity(frames());
    for _ in 0..frames() {
        let t0 = std::time::Instant::now();
        rt.update(|_, _tx| {});
        rt.frame(dt);
        rebuilt.push(t0.elapsed().as_secs_f64() * 1000.0);
    }
    report(&format!("{label} view+layout+paint"), rebuilt);

    // Phase 3: streaming update — one token arrives in the last answer each frame.
    let mut streaming = Vec::with_capacity(frames());
    for i in 0..frames() {
        let t0 = std::time::Instant::now();
        rt.update(|s, tx| {
            if let Some(session) = &mut s.session {
                let last = session.value["items"].as_array().and_then(|items| items.iter().rfind(|item| item["kind"] == "assistant")).map(|item| item["id"].clone());
                session.apply_event(&serde_json::json!({"type": "delta", "itemId": last, "field": "text", "append": format!(" token{i}")}));
            }
            s.apply_stream(tx);
        });
        rt.frame(dt);
        streaming.push(t0.elapsed().as_secs_f64() * 1000.0);
    }
    report(&format!("{label} streaming"), streaming);
}

fn breakdown(label: &str, unified: bool) {
    let mut s = heavy_state(unified);
    let time = |name: &str, f: &mut dyn FnMut()| {
        let mut times = Vec::with_capacity(100);
        for _ in 0..100 {
            let t0 = std::time::Instant::now();
            f();
            times.push(t0.elapsed().as_secs_f64() * 1000.0);
        }
        times.sort_by(f64::total_cmp);
        println!("  {label} {name}: p50={:.3}ms p95={:.3}ms max={:.3}ms", pct(&times, 0.50), pct(&times, 0.95), times.last().copied().unwrap_or(0.0));
    };
    if unified {
        time("unified_items", &mut || { std::hint::black_box(sidebar_ui::unified_items(&s)); });
        time("refresh_places", &mut || { unified_sidebar::refresh_places(&mut s, 1.0); });
    } else {
        time("sidebar_model", &mut || { std::hint::black_box(session_nav::sidebar_model(&s)); });
    }
    time("fold", &mut || { if let Some(session) = &s.session { std::hint::black_box(fold::fold(&session.value)); } });
    time("apply_session", &mut || { s.apply_session(); });
    let mut word = |s: &mut State| {
        let session = s.session.as_mut().unwrap();
        let last = session.value["items"].as_array().and_then(|items| items.iter().rfind(|item| item["kind"] == "assistant")).map(|item| item["id"].clone());
        assert!(session.apply_event(&serde_json::json!({"type": "delta", "itemId": last, "field": "text", "append": " word"})));
    };
    time("one streamed word", &mut || { word(&mut s); s.apply_session(); });
}

/// Two chats taking turns: the frame that switches, and the one after it.
fn switching(label: &str, unified: bool) {
    let mut s = heavy_state(unified);
    let mut other = serde_json::from_str::<serde_json::Value>(&bench_record()).unwrap();
    for key in ["chatId", "sessionId", "title"] { other[key] = serde_json::json!("other-chat"); }
    for native in [("bench-chat", serde_json::from_str(&bench_record()).unwrap()), ("other-chat", other)] {
        s.adopt_native_session(session::Session::recorded("http://127.0.0.1:9", native.0, native.1));
    }
    let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    rt.poll = Some(poll);
    for _ in 0..60 { rt.frame(1.0 / 144.0); }
    let mut parts = [const { Vec::new() }; 3];
    for i in 0..frames().min(40) {
        let ms = |at: std::time::Instant| at.elapsed().as_secs_f64() * 1000.0;
        let at = std::time::Instant::now();
        rt.update(|s, _| s.activate_tab(i % 2));
        parts[0].push(ms(at));
        for part in 1..3 { let at = std::time::Instant::now(); rt.frame(1.0 / 144.0); parts[part].push(ms(at)); }
        for _ in 0..10 { rt.frame(1.0 / 30.0); }
    }
    for (name, times) in ["press", "first frame", "second frame"].into_iter().zip(parts) { report(&format!("{label} switch {name}"), times); }
}

#[test]
#[ignore]
fn perf_heavy_frames() {
    breakdown("classic", false);
    switching("classic", false);
    switching("unified", true);
    breakdown("unified", true);
    measure("classic", false);
    measure("unified", true);
}

/// One word a frame into an answer that is already `kilobytes` long.
fn long_answer(kilobytes: usize) {
    let mut s = heavy_state(true);
    let mut text = String::new();
    let mut i = 0;
    while text.len() < kilobytes * 1024 {
        text += &format!("## Step {i}\n\nThe cache keeps **one** entry per `key{i}`, so a second reader waits for the first and then reads what it wrote. That holds for [every caller](https://example.com/{i}) we have today.\n\n- first point about step {i}\n- second point, with `code`\n\n```rust\nfn step_{i}(key: &str) -> usize {{\n    let found = cache.get(key);\n    found.map_or(0, |entry| entry.len())\n}}\n```\n\n");
        i += 1;
    }
    let mut record: serde_json::Value = serde_json::from_str(&bench_record()).unwrap();
    record["status"] = "running".into();
    let last = record["items"].as_array_mut().unwrap().last_mut().unwrap();
    last["text"] = (text + "Now the last part").into();
    last["streaming"] = true.into();
    last.as_object_mut().unwrap().remove("endedAt");
    s.load_record(&record.to_string());
    s.session = Some(session::Session::recorded("http://127.0.0.1:9", "bench-chat", record));
    let mut rt = rune::Runtime::new(s, crate::view, (1280.0, 800.0), rune::Env::new(true, 1.0));
    rt.poll = Some(poll);
    for _ in 0..120 { rt.frame(1.0 / 144.0); }
    rt.update(|s, _| assert!(s.turns.last().unwrap().running));
    let (mut fold, mut frame) = (Vec::new(), Vec::new());
    for i in 0..frames() {
        let at = std::time::Instant::now();
        rt.update(|s, tx| {
            let session = s.session.as_mut().unwrap();
            let last = session.value["items"].as_array().and_then(|items| items.last()).map(|item| item["id"].clone());
            assert!(session.apply_event(&serde_json::json!({"type": "delta", "itemId": last, "field": "text", "append": format!(" token{i}")})));
            s.apply_stream(tx);
        });
        fold.push(at.elapsed().as_secs_f64() * 1000.0);
        let at = std::time::Instant::now();
        rt.frame(1.0 / 144.0);
        frame.push(at.elapsed().as_secs_f64() * 1000.0);
    }
    report(&format!("{kilobytes:>3} KB answer, state"), fold);
    report(&format!("{kilobytes:>3} KB answer, frame"), frame);
    rt.update(|s, _| {
        let source = &s.turns.last().unwrap().answer;
        let at = std::time::Instant::now();
        for _ in 0..100 { std::hint::black_box(feed::blocks(source, true)); }
        println!("      splitting {} bytes into blocks: {:.3}ms", source.len(), at.elapsed().as_secs_f64() * 10.0);
    });
}

#[test]
#[ignore]
fn perf_long_answer() { for kilobytes in [1, 5, 20, 60] { long_answer(kilobytes); } }

/// One prompt answered with hundreds of calls, a reply every other one: the shape a long agent session has.
pub(crate) fn agent_record(calls: usize) -> serde_json::Value {
    let at = 1_700_000_000_000u64;
    let mut items = vec![serde_json::json!({"kind": "user", "id": "u0", "text": "Fix it everywhere", "at": at})];
    for i in 0..calls {
        let at = at + 1000 * (i as u64 + 1);
        items.push(serde_json::json!({"kind": "assistant", "id": format!("a{i}"), "text": if i % 2 == 0 { format!("Step {i} is done. The cache keeps **one** entry per `key{i}`, so the next reader waits for it.\n\n- first point\n- second point, with `code`") } else { String::new() }, "thinking": format!("Checking step {i} before the next call."), "streaming": false, "at": at, "endedAt": at + 200}));
        let output = (0..60).map(|line| format!("src/part_{i}.rs:{line}: let found = cache.get(key);")).collect::<Vec<_>>().join("\n");
        items.push(serde_json::json!({"kind": "tool", "id": format!("t{i}"), "name": "Bash", "category": "command", "status": "done", "args": serde_json::json!({"command": format!("rg -n cache src/part_{i}.rs && cargo test part_{i}")}).to_string(), "summary": format!("rg -n cache src/part_{i}.rs"), "paths": [], "truncated": false, "output": output, "at": at + 300, "endedAt": at + 900}));
    }
    items.push(serde_json::json!({"kind": "assistant", "id": "end", "text": "All of it is fixed.", "thinking": "", "streaming": false, "at": at + 9_000_000, "endedAt": at + 9_001_000}));
    let mut record: serde_json::Value = serde_json::from_str(&bench_record()).unwrap();
    record["items"] = items.into();
    record
}

/// One measured frame, on its own so a profiler can be told to count only this (`callgrind --toggle-collect='*bench_step*'`).
#[inline(never)]
fn bench_step(rt: &mut rune::Runtime<State>, i: usize, dt: f64, act: &mut dyn FnMut(&mut rune::Runtime<State>, usize)) { act(rt, i); rt.frame(dt); }

/// Typing, scrolling and folding in one long chat, in a tall window (`AWUI_BENCH_CHAT=<a chat's JSON>` for a real one).
#[test]
#[ignore]
fn perf_long_session() {
    let given = std::env::var("AWUI_BENCH_CHAT").ok().map(|path| serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap());
    for (label, record) in given.map_or_else(|| vec![("  5 calls", agent_record(5)), (" 40 calls", agent_record(40)), ("160 calls", agent_record(160))], |chat| vec![("given chat", chat)]) {
        let mut s = heavy_state(true);
        s.sidebar_pref = Some(false);
        s.load_record(&record.to_string());
        s.session = Some(session::Session::recorded("http://127.0.0.1:9", "bench-chat", record));
        let mut rt = rune::Runtime::new(s, crate::view, (1080.0, 1920.0), rune::Env::new(true, 1.0));
        rt.poll = Some(poll);
        let dt = 1.0 / 160.0;
        for _ in 0..200 { rt.frame(dt); }
        let only = std::env::var("AWUI_BENCH_ONLY").ok();
        let mut timed = |rt: &mut rune::Runtime<State>, what: &str, n: usize, act: &mut dyn FnMut(&mut rune::Runtime<State>, usize)| {
            let n = match &only { Some(o) if what.contains(o.as_str()) => n, Some(_) => 0, None => n };
            if n == 0 { return; }
            let mut times = Vec::new();
            for i in 0..n { let at = std::time::Instant::now(); bench_step(rt, i, dt, act); times.push(at.elapsed().as_secs_f64() * 1000.0); }
            report(&format!("{label} {what}"), times);
        };
        timed(&mut rt, "still   ", 100, &mut |_, _| {});
        timed(&mut rt, "rebuild ", 100, &mut |rt, _| rt.update(|_, _| {}));
        rt.update(|_, tx| tx.focus("composer-input", false));
        for _ in 0..20 { rt.frame(dt); }
        timed(&mut rt, "typing  ", 200, &mut |rt, i| if i % 4 == 0 { rt.key(rune::KeyEvent { key: rune::Key::Text("a".into()), mods: Default::default() }) });
        if only.is_none() { rt.update(|s, _| assert!(s.draft.text.len() >= 50, "the words went into the composer: {:?}", s.draft.text)); }
        timed(&mut rt, "scroll up", 300, &mut |rt, _| rt.wheel(540.0, 700.0, 60.0));
        timed(&mut rt, "scroll dn", 300, &mut |rt, _| rt.wheel(540.0, 700.0, -60.0));
        for _ in 0..200 { rt.frame(dt); }
        let calls: Vec<String> = rt.elements().iter().filter(|e| e.visible[3] > 20.0 && e.rect[1] > 300.0 && e.rect[1] < 1500.0).filter_map(|e| e.key.clone()).filter(|k| k.starts_with("call-") && k.ends_with("-head")).collect();
        if let Some(call) = calls.first().cloned() {
            timed(&mut rt, "call fold", 280, &mut |rt, i| if i % 70 == 0 { rt.click(&call) });
        } else { println!("{label}: no call head among {:?}", rt.elements().iter().filter_map(|e| e.key.clone()).filter(|k| k.contains("call")).take(8).collect::<Vec<_>>()); }
        for (what, open, panel) in [("+sidebar", true, false), ("+panel  ", false, true)] {
            rt.update(|s, _| { s.sidebar_pref = Some(open); s.ctx_open = panel; });
            for _ in 0..200 { rt.frame(dt); }
            timed(&mut rt, what, 100, &mut |rt, _| rt.update(|_, _| {}));
        }
        rt.update(|s, _| { s.sidebar_pref = Some(false); s.ctx_open = false; });
        // The same chat with its run still going: a word every other frame, into a thought after the last call.
        rt.update(|s, tx| {
            let session = s.session.as_mut().unwrap();
            session.value["status"] = "running".into();
            let items = session.value["items"].as_array_mut().unwrap();
            while items.last().is_some_and(|item| item["kind"] != "tool") { items.pop(); }
            items.push(serde_json::json!({"kind": "assistant", "id": "now", "text": "", "thinking": "Reading on", "streaming": true, "at": 1_700_009_000_000u64}));
            s.apply_stream(tx);
        });
        for _ in 0..200 { rt.frame(dt); }
        rt.update(|s, _| assert!(s.turns.last().unwrap().running));
        timed(&mut rt, "live    ", 300, &mut |rt, i| if i % 2 == 0 { rt.update(|s, tx| {
            assert!(s.session.as_mut().unwrap().apply_event(&serde_json::json!({"type": "delta", "itemId": "now", "field": "thinking", "append": format!(" word{i}")})));
            s.apply_stream(tx);
        }) });
    }
}

/// Typing beside a run that is still going, in a large window with hundreds of chats listed: what a key costs over the
/// frames the run's own spinner draws anyway. `AWUI_BENCH_ONLY` picks one case by its name.
#[test]
#[ignore]
fn perf_typing() {
    let dt = 1.0 / 160.0;
    let only = std::env::var("AWUI_BENCH_ONLY").ok();
    for (label, running, panel, draft) in [("idle", false, false, 40), ("idle+panel", false, true, 40), ("run", true, false, 40), ("run+panel", true, true, 40), ("run+panel, 4 KB draft", true, true, 4096)] {
        if only.as_ref().is_some_and(|only| only != label) { continue; }
        let mut s = heavy_state(true);
        s.sidebar_pref = Some(false);
        s.ctx_open = panel;
        let mut record = agent_record(4);
        if running {
            record["status"] = "running".into();
            let items = record["items"].as_array_mut().unwrap();
            items.pop();
            let call = items.last_mut().unwrap();
            call["status"] = "running".into();
            call.as_object_mut().unwrap().remove("endedAt");
        }
        s.load_record(&record.to_string());
        s.session = Some(session::Session::recorded("http://127.0.0.1:9", "bench-chat", record));
        s.draft = TextEdit::new(&"some words here ".repeat(draft / 16));
        let mut rt = rune::Runtime::new(s, crate::view, (2516.0, 1360.0), rune::Env::new(true, 1.5));
        rt.poll = Some(poll);
        for _ in 0..300 { rt.frame(dt); }
        rt.update(|_, tx| tx.focus("composer-input", false));
        for _ in 0..200 { rt.frame(dt); }
        let ms = |at: std::time::Instant| at.elapsed().as_secs_f64() * 1000.0;
        let (mut still, mut key, mut first, mut after) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for _ in 0..frames() { let at = std::time::Instant::now(); rt.frame(dt); still.push(ms(at)); }
        for _ in 0..frames() {
            let at = std::time::Instant::now();
            rt.key(rune::KeyEvent { key: rune::Key::Text("a".into()), mods: Default::default() });
            key.push(ms(at));
            let at = std::time::Instant::now();
            rt.frame(dt);
            first.push(ms(at));
            for _ in 0..7 { let at = std::time::Instant::now(); rt.frame(dt); after.push(ms(at)); }
        }
        let mut polled = Vec::new();
        for _ in 0..frames() { rt.update(|s, tx| { let at = std::time::Instant::now(); poll(s, s.now + dt, tx); polled.push(ms(at)); }); }
        for (what, times) in [("no key", still), ("key", key), ("key's frame", first), ("frames after", after), ("poll alone", polled)] { report(&format!("{label}: {what}"), times); }
    }
}
