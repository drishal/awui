//! Every golden file has its Rust test: `tests/fixtures/view/<module>.json` needs `tests/golden_<module>.rs`.
mod common;

#[test]
fn every_golden_file_has_a_rust_test() {
    let tests = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let mut missing = Vec::new();
    for entry in std::fs::read_dir(common::folder()).unwrap().flatten() {
        let path = entry.path();
        let Some(module) = path.file_stem().and_then(|s| s.to_str()).filter(|_| path.extension().is_some_and(|x| x == "json")) else { continue };
        let test = tests.join(format!("golden_{}.rs", module.replace('-', "_")));
        if !test.exists() {
            missing.push(format!("{module}: no {}", test.display()));
        }
    }
    assert!(missing.is_empty(), "{}", missing.join("\n"));
}
