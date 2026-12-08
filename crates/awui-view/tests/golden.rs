//! The Rust half of the differential harness (`tests/unit/view-golden.test.ts` is the TS half): every golden file in
//! `tests/fixtures/view` is a module's cases with the web's answers, and each port must give the same JSON. A module with
//! a file but no arm here fails, so a TS case can never be added without its Rust answer being checked.

use serde_json::{Value, json};

fn f(args: &[Value], i: usize) -> f64 {
    args.get(i).and_then(Value::as_f64).unwrap_or_else(|| panic!("argument {i} is not a number: {args:?}"))
}

fn s(args: &[Value], i: usize) -> &str {
    args.get(i).and_then(Value::as_str).unwrap_or_else(|| panic!("argument {i} is not a string: {args:?}"))
}

/// The port's answer for one case, or `None` when the module has no such function here.
fn answer(module: &str, fun: &str, args: &[Value]) -> Option<Value> {
    use awui_view::words;
    Some(match (module, fun) {
        ("time-words", "formatDuration") => json!(words::format_duration(f(args, 0))),
        ("time-words", "formatSpan") => json!(words::format_span(f(args, 0))),
        ("time-words", "ago") => json!(words::ago(f(args, 0), f(args, 1))),
        ("relative-path", "relativePath") => json!(words::relative_path(s(args, 0), s(args, 1))),
        _ => return None,
    })
}

#[test]
fn every_ported_module_answers_as_the_web_does() {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/view");
    let mut files: Vec<_> = std::fs::read_dir(&folder).expect("tests/fixtures/view exists").flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "json")).collect();
    files.sort();
    assert!(!files.is_empty(), "no golden files in {}", folder.display());
    let mut wrong = Vec::new();
    let mut checked = 0;
    for file in files {
        let golden: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        let module = golden["module"].as_str().unwrap().to_string();
        for case in golden["cases"].as_array().unwrap() {
            let fun = case["fn"].as_str().unwrap();
            let args = case["args"].as_array().unwrap();
            let Some(got) = answer(&module, fun, args) else {
                wrong.push(format!("{module}.{fun}: no Rust port is wired in tests/golden.rs"));
                continue;
            };
            checked += 1;
            if got != case["out"] {
                wrong.push(format!("{module}.{fun}({}) = {got}, the web says {}", serde_json::to_string(args).unwrap(), case["out"]));
            }
        }
    }
    assert!(wrong.is_empty(), "{} of the cases differ:\n{}", wrong.len(), wrong.join("\n"));
    assert!(checked > 0);
}
