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
    s.sessions = inbox::demo_overview(&feed::inbox(SESSIONS), wall_ms());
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
