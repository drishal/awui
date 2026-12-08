//! The Rust half of the differential harness (`tests/unit/view-golden.test.ts` is the TS half): a golden file in
//! `tests/fixtures/view` is one module's cases with the web's answers, and its `tests/golden_<module>.rs` runs the port
//! over them through `check`. One file per module, so ports written in parallel never edit the same test.
#![allow(dead_code)]

use serde_json::Value;
use std::path::PathBuf;

/// The folder of golden files.
pub fn folder() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/view")
}

/// Run `answer` over every case of `module`'s golden file and fail with each difference. `answer` returns `None` for a
/// function the port does not have, which fails too: a TS case is never added without its Rust answer being checked.
pub fn check(module: &str, answer: impl Fn(&str, &[Value]) -> Option<Value>) {
    let file = folder().join(format!("{module}.json"));
    let text = std::fs::read_to_string(&file).unwrap_or_else(|e| panic!("{}: {e}", file.display()));
    let golden: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(golden["module"], module);
    let cases = golden["cases"].as_array().unwrap();
    assert!(!cases.is_empty(), "{module} has no cases");
    let mut wrong = Vec::new();
    for case in cases {
        let fun = case["fn"].as_str().unwrap();
        let args = case["args"].as_array().unwrap();
        match answer(fun, args) {
            None => wrong.push(format!("{module}.{fun}: no Rust port answers it")),
            Some(got) if !same(&got, &case["out"]) => wrong.push(format!("{module}.{fun}({}) = {got}, the web says {}", serde_json::to_string(args).unwrap(), case["out"])),
            Some(_) => {}
        }
    }
    assert!(wrong.is_empty(), "{} of {} cases differ:\n{}", wrong.len(), cases.len(), wrong.join("\n"));
}

/// JSON equality as JavaScript sees it: a number is its value, so Rust's `1.0` equals the web's `1`, and an absent
/// field equals one that is `null` (`JSON.stringify` drops `undefined`, and a port may say `None` either way).
pub fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x.as_f64() == y.as_f64(),
        (Value::Array(x), Value::Array(y)) => x.len() == y.len() && x.iter().zip(y).all(|(x, y)| same(x, y)),
        (Value::Object(x), Value::Object(y)) => {
            let keys: std::collections::BTreeSet<&String> = x.keys().chain(y.keys()).collect();
            keys.into_iter().all(|k| same(x.get(k).unwrap_or(&Value::Null), y.get(k).unwrap_or(&Value::Null)))
        }
        _ => a == b,
    }
}

/// Argument `i` as a number.
pub fn num(args: &[Value], i: usize) -> f64 {
    args.get(i).and_then(Value::as_f64).unwrap_or_else(|| panic!("argument {i} is not a number: {args:?}"))
}

/// Argument `i` as a string.
pub fn str(args: &[Value], i: usize) -> &str {
    args.get(i).and_then(Value::as_str).unwrap_or_else(|| panic!("argument {i} is not a string: {args:?}"))
}

/// Argument `i` decoded into a type (a struct the TS passed as an object).
pub fn arg<T: serde::de::DeserializeOwned>(args: &[Value], i: usize) -> T {
    serde_json::from_value(args.get(i).cloned().unwrap_or(Value::Null)).unwrap_or_else(|e| panic!("argument {i}: {e}: {args:?}"))
}
