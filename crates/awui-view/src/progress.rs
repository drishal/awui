//! How far a running command has got, line by line: the `PhaseReader` and `testProgress` half of
//! `src/shared/output-facts.ts`. A client reads a whole (head and tail) output through
//! [`test_progress`](crate::output_facts::test_progress); `awui jobwatch` feeds a [`ProgressReader`] every line as it is
//! printed, so nothing it counts is ever cut away.
use std::sync::LazyLock;

use regex::Regex;

use crate::output_facts::{self as facts, TestProgress};

/// Where a long output was cut to head and tail: lines counted one by one would come up short past it.
static CUT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"…\[[0-9]+ chars omitted\]…").expect("a fixed pattern"));

/// One tool's phase of the output ("tests", "crates", …).
#[derive(Debug, Clone, Default)]
struct Phase {
    unit: &'static str,
    done: f64,
    total: f64,
    failed: f64,
    current: Option<String>,
    /// Counted a line at a time, so a cut output counts short.
    counted: bool,
}

#[derive(Debug, Default)]
struct Shard {
    total: f64,
    done: f64,
    failed: f64,
    failures: Vec<f64>,
}

/// Everything read so far. `latest` names the phase that spoke last; none means the announced test runs (`shards`).
#[derive(Debug, Default)]
pub struct ProgressReader {
    phases: Vec<Phase>,
    latest: Option<&'static str>,
    seen: std::collections::HashSet<String>,
    /// node:test's open suites: their own closing line is not a test.
    suites: Vec<String>,
    /// The indent of the plan a TAP suite just closed with: the next, shallower "ok" is that suite.
    plan: Option<usize>,
    node_over: bool,
    /// cargo-nextest prints each failed test's own captured "running 1 test" output.
    nextest: bool,
    shards: Vec<(String, Shard)>,
    current: Option<String>,
    pytest_percent: Option<f64>,
}

macro_rules! patterns {
    ($($name:ident = $pattern:expr;)*) => { $(static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new($pattern).expect("a fixed pattern"));)* };
}
patterns! {
    VITEST = r"^Test Files\s+(.*?)\s*\(([0-9]+)\)$";
    VITEST_PART = r"([0-9]+) ([A-Za-z0-9_]+)";
    JEST = r"^Test Suites: (.*?)([0-9]+)(?: of ([0-9]+))? total$";
    FAILED = r"([0-9]+) failed";
    VITEST_NOW = r"^❯ (\S+\.[A-Za-z0-9_]+) [0-9]+/[0-9]+$";
    VITEST_FILE = r"^[✓❯×✗] (\S+\.(?:test|spec)\.[A-Za-z0-9_]+) \([0-9]+ tests?\b(.*)$";
    JEST_FILE = r"^(?:PASS|FAIL) (\S+\.[A-Za-z0-9_]+)(?: \([0-9.]+ m?s\))?$";
    NEXTEST_START = r"^Starting ([0-9]+) tests? across [0-9]+ binar";
    NEXTEST_LINE = r"^(?:TRY [0-9]+ )?([A-Z]+) \[[^\]]*\] \(\s*([0-9]+)/([0-9]+)\) (.+)$";
    NEXTEST_BAR = r"^Running \[[0-9: ]+\][^0-9]*?([0-9]+)/([0-9]+): ?(.*)$";
    NODE_SUITE = r"^▶ (.+)$";
    NODE_LINE = r"^([✔✖﹣]) (.+?) \([0-9.]+ms\)(?: # .*)?$";
    NODE_TOTAL = r"^(?:ℹ|#) tests ([0-9]+)$";
    TAP_PLAN = r"^(\s*)1\.\.([0-9]+)$";
    TAP_LINE = r"^(\s*)(not )?ok [0-9]+ (?:- )?(.+?)(?: # .*)?$";
    BUN_PIPE = r"^\((pass|fail|skip|todo)\) (.+?)(?: \[[0-9.]+m?s\])?$";
    BUN_LINE = r"^([✓✗]) (.+) \[[0-9.]+m?s\]$";
    CARGO_BAR = r"^Building \[[=> ]*\]\s+([0-9]+)/([0-9]+)(?:: (.*))?$";
    CARGO_LINE = r"^(?:Compiling|Checking) (\S+) v[0-9]";
    NIX_BAR = r"^\[([^\]]* (?:built|copied)\b[^\]]*)\] ?(.*)$";
    NIX_BUILT = r"([0-9]+)/([0-9]+) built\b(?: \(([0-9]+) failed\))?";
    NIX_COPIED = r"([0-9]+)/([0-9]+) copied\b(?: \(([0-9]+) failed\))?";
    NOM = r"∑ ⏵ ([0-9]+) │ ✔ ([0-9]+) │ ⏸ ([0-9]+)";
    NIX_PLAN = r"^th(?:is|ese ([0-9]+)) (derivation|path)s? will be (?:built|fetched)\b.*:$";
    NIX_LINE = r"^(building|copying path) '/nix/store/[a-z0-9]{32}-(.+?)(?:\.drv)?'";
    STEP = r"^\[\s*([0-9]+)/([0-9]+)\] (\S.*)$";
    PERCENT = r"^\[\s*([0-9]{1,3})%\] (\S.*)$";
}

fn num(m: &regex::Captures<'_>, at: usize) -> f64 {
    m.get(at).and_then(|m| m.as_str().parse().ok()).unwrap_or(0.0)
}

fn failed_in(text: &str) -> f64 {
    FAILED.captures(text).map_or(0.0, |m| num(&m, 1))
}

/// An output as the lines a person saw: a cursor move (how nom, Vitest and nextest redraw) and a bare carriage return
/// both start a new one, and the colours are gone.
pub fn progress_lines(output: &str) -> Vec<String> {
    let mut text = String::with_capacity(output.len());
    let mut rest = output;
    while let Some(at) = rest.find("\u{1b}[") {
        text.push_str(&rest[..at]);
        let tail = &rest[at + 2..];
        let end = tail.find(|c: char| !matches!(c, '0'..='9' | ';' | '?')).unwrap_or(tail.len());
        match tail[end..].chars().next() {
            Some(c) if c.is_ascii_alphabetic() => {
                if matches!(c, 'A' | 'B' | 'E' | 'F' | 'G' | 'H') && !tail[..end].contains('?') { text.push('\n'); }
                rest = &tail[end + 1..];
            }
            _ => rest = &tail[end..],
        }
    }
    text.push_str(rest);
    text.replace("\r\n", "\n").split(['\n', '\r']).map(str::to_owned).collect()
}

impl ProgressReader {
    fn phase(&mut self, unit: &'static str) -> &mut Phase {
        self.latest = Some(unit);
        let at = self.phases.iter().position(|p| p.unit == unit).unwrap_or_else(|| {
            self.phases.push(Phase { unit, ..Phase::default() });
            self.phases.len() - 1
        });
        &mut self.phases[at]
    }

    fn known(&self, unit: &str) -> Option<&Phase> {
        self.phases.iter().find(|p| p.unit == unit)
    }

    fn count(&mut self, unit: &'static str, failed: bool, current: &str) -> bool {
        let p = self.phase(unit);
        p.counted = true;
        p.done += 1.0;
        if failed { p.failed += 1.0; }
        p.current = Some(current.into());
        true
    }

    fn set(&mut self, unit: &'static str, done: f64, total: f64, failed: f64, current: Option<&str>) -> bool {
        let p = self.phase(unit);
        // A new total is a new run; the same one, or the first one after a bare count, keeps the failures seen.
        p.failed = failed.max(if p.total == total || p.total == 0.0 { p.failed } else { 0.0 });
        p.done = done;
        p.total = total;
        p.counted = false;
        if let Some(current) = current.filter(|c| !c.is_empty()) { p.current = Some(current.into()); }
        true
    }

    /// Whether this line was one of the tools' the announced test runs below do not cover.
    fn feed_phase(&mut self, raw: &str, tests: bool) -> bool {
        let line = crate::strings::trim_js(raw);
        if line.is_empty() { return false; }
        // Vitest's live summary, and Jest's: files, because the number of tests grows as files are read.
        if let Some(m) = VITEST.captures(line) {
            let parts = VITEST_PART.captures_iter(&m[1]).map(|p| (num(&p, 1), p[2].to_string())).collect::<Vec<_>>();
            let failed = parts.iter().find(|(_, word)| word == "failed").map_or(0.0, |(n, _)| *n);
            return self.set("files", parts.iter().map(|(n, _)| n).sum(), num(&m, 2), failed, None);
        }
        if let Some(m) = JEST.captures(line) {
            return self.set("files", num(&m, 2), num(&m, if m.get(3).is_some() { 3 } else { 2 }), failed_in(&m[1]), None);
        }
        if let Some(m) = VITEST_NOW.captures(line) {
            self.phase("files").current = Some(m[1].into());
            return true;
        }
        // One line a file, all a piped Vitest or Jest says until the end.
        if let Some(m) = VITEST_FILE.captures(line).or_else(|| JEST_FILE.captures(line)) {
            let file = m[1].to_string();
            if self.phase("files").total > 0.0 || !self.seen.insert(file.clone()) { return true; }
            return self.count("files", line.starts_with("FAIL") || m.get(2).is_some_and(|rest| FAILED.is_match(rest.as_str())), &file);
        }
        // cargo-nextest: the total, a line per test, and the terminal's bar.
        if let Some(m) = NEXTEST_START.captures(line) {
            self.nextest = true;
            self.phases.retain(|p| p.unit != "tests");
            return self.set("tests", 0.0, num(&m, 1), 0.0, None);
        }
        if let Some(m) = NEXTEST_LINE.captures(line) {
            let failed = !matches!(&m[1], "PASS" | "LEAK" | "FLAKY" | "SLOW") && self.seen.insert(m[2].into());
            let p = self.phase("tests");
            p.total = num(&m, 3);
            p.done = p.done.max(num(&m, 2));
            if failed { p.failed += 1.0; }
            p.current = Some(m[4].into());
            return true;
        }
        if let Some(m) = NEXTEST_BAR.captures(line) {
            return self.set("tests", num(&m, 1), num(&m, 2), failed_in(&m[3]), None);
        }
        // node:test, on a terminal and as TAP; a plan announced first (bats) is the total.
        if let Some(m) = NODE_SUITE.captures(line) {
            self.suites.push(m[1].into());
            return true;
        }
        if let Some(m) = NODE_LINE.captures(line) {
            if let Some(at) = self.suites.iter().rposition(|suite| suite == &m[2]) { self.suites.remove(at); }
            else if !self.node_over { self.count("tests", &m[1] == "✖", &m[2]); }
            return true;
        }
        if let Some(m) = NODE_TOTAL.captures(line) {
            self.node_over = true;
            return self.set("tests", num(&m, 1), num(&m, 1), 0.0, None);
        }
        let whole = crate::strings::trim_js_end(raw);
        if let Some(m) = TAP_PLAN.captures(whole) {
            let indent = m[1].chars().count();
            if indent > 0 { self.plan = Some(indent); }
            else if self.known("tests").is_none() && num(&m, 2) > 0.0 { self.phase("tests").total = num(&m, 2); }
            return true;
        }
        if let Some(m) = TAP_LINE.captures(whole) {
            let suite = self.plan.take().is_some_and(|plan| m[1].chars().count() < plan);
            return suite || self.count("tests", m.get(2).is_some(), &m[3]);
        }
        // Bun: "(pass) name [1.2ms]" piped, "✓ name [1.2ms]" on a terminal.
        if let Some(m) = BUN_PIPE.captures(line).or_else(|| BUN_LINE.captures(line)) {
            return self.count("tests", matches!(&m[1], "fail" | "✗"), &m[2]);
        }
        // cargo build: the terminal's bar, or a line per crate.
        if let Some(m) = CARGO_BAR.captures(line) {
            return self.set("crates", num(&m, 1), num(&m, 2), 0.0, m.get(3).map(|c| c.as_str()));
        }
        if line.starts_with("Finished `") {
            if let Some(p) = self.phases.iter_mut().find(|p| p.unit == "crates" && p.total > 0.0) { p.done = p.total; }
            return true;
        }
        if let Some(m) = CARGO_LINE.captures(line) {
            return self.phase("crates").total > 0.0 || self.count("crates", false, &m[1]);
        }
        // Nix on a terminal: "[1/4/9 built, 2/30 copied (…)] building x" is running/done/expected.
        if let Some(m) = NIX_BAR.captures(line) {
            let (at, unit) = match NIX_BUILT.captures(&m[1]) {
                Some(built) => (Some(built), "builds"),
                None => (NIX_COPIED.captures(&m[1]), "paths"),
            };
            return at.is_none_or(|at| self.set(unit, num(&at, 1), num(&at, 2), num(&at, 3), Some(&m[2])));
        }
        // nom (which nh runs): its totals row, running, done and waiting builds.
        if let Some(m) = NOM.captures(line) {
            return self.set("builds", num(&m, 2), num(&m, 1) + num(&m, 2) + num(&m, 3), 0.0, None);
        }
        // Nix piped: the plan, then a line as each build or download starts (so the one before it is done).
        if let Some(m) = NIX_PLAN.captures(line) {
            let unit = if &m[2] == "derivation" { "builds" } else { "paths" };
            // The builds are announced first: they start a new plan, and so do downloads after a build has run.
            if unit == "builds" || self.known("builds").is_some_and(|p| p.current.is_some()) { self.phases.clear(); }
            let p = self.phase(unit);
            p.total = if m.get(1).is_some() { num(&m, 1) } else { 1.0 };
            p.failed = 0.0;
            p.done = -1.0;
            p.counted = true;
            return true;
        }
        if let Some(m) = NIX_LINE.captures(line) {
            let unit = if &m[1] == "building" { "builds" } else { "paths" };
            let building = self.known("builds").is_some_and(|p| p.current.is_some());
            let Some(p) = self.phases.iter_mut().find(|p| p.unit == unit && p.total > 0.0) else { return true };
            p.done = (p.done + 1.0).min(p.total);
            p.current = Some(m[2].into());
            // Downloads run beside builds: once anything builds, the builds are the bar.
            if unit == "builds" || !building { self.latest = Some(unit); }
            return true;
        }
        // ninja, cmake and yarn: only while no better-known tool is talking, since any program may print a "[3/5]".
        if tests || self.latest.is_some_and(|unit| !matches!(unit, "steps" | "%")) { return false; }
        if let Some(m) = STEP.captures(line).filter(|m| !m[3].contains(" › ") && num(m, 2) > 1.0 && num(m, 1) <= num(m, 2)) {
            return self.set("steps", num(&m, 1), num(&m, 2), 0.0, Some(&m[3]));
        }
        if let Some(m) = PERCENT.captures(line).filter(|m| num(m, 1) <= 100.0) {
            return self.set("%", num(&m, 1), 100.0, 0.0, Some(&m[2]));
        }
        false
    }

    /// One line of the output, without its line ending.
    pub fn feed(&mut self, raw: &str) {
        let (key, line) = raw.strip_prefix('[').and_then(|rest| {
            let digits = facts::digits_after(rest);
            (digits > 0 && rest[digits..].starts_with("] ")).then(|| (&rest[..digits], &rest[digits + 2..]))
        }).unwrap_or(("", raw));
        let tests = self.shards.iter().any(|(_, shard)| shard.total > 0.0);
        if self.feed_phase(line, tests) || self.nextest { return; }
        let at = self.shards.iter().position(|(k, _)| k == key).unwrap_or_else(|| {
            self.shards.push((key.into(), Shard::default()));
            self.shards.len() - 1
        });
        let shard = &mut self.shards[at].1;
        let before = shard.total;
        let trimmed = line.trim();
        let current = &mut self.current;
        if let Some(n) = facts::running_tests(trimmed).filter(|_| trimmed.contains(" using ")) { shard.total = n; }
        else if let Some((n, total, name)) = facts::pw_counter(trimmed) { shard.total = total; shard.done = shard.done.max(n - 1.0); *current = Some(name.trim().into()); }
        else if let Some((symbol, n, name)) = facts::pw_report(line) {
            shard.done = shard.done.max(n);
            if matches!(symbol, '✘' | '×') && !shard.failures.contains(&n) { shard.failures.push(n); shard.failed += 1.0; }
            *current = Some(facts::strip_duration(name).into());
        }
        else if let Some(n) = facts::numbered_failure(line) { shard.failed = shard.failed.max(n); }
        else if let Some(n) = facts::after_number(trimmed, "collected ", " item") { shard.total = n; }
        else if let Some((name, results, percent)) = facts::pytest_letters(trimmed) {
            shard.done += results.chars().count() as f64;
            shard.failed += results.chars().filter(|c| matches!(c, 'F' | 'E')).count() as f64;
            *current = Some(name.into());
            self.pytest_percent = Some(percent);
        }
        else if let Some((name, outcome, percent)) = facts::pytest_verbose(trimmed) {
            shard.done += 1.0;
            if matches!(outcome, "FAILED" | "ERROR") { shard.failed += 1.0; }
            *current = Some(name.into());
            self.pytest_percent = Some(percent);
        }
        else if let Some(n) = facts::after_number(trimmed, "running ", " test") { shard.total += n; }
        else if let Some((name, outcome)) = facts::cargo_test_line(trimmed) {
            shard.done += 1.0;
            if outcome == "FAILED" { shard.failed += 1.0; }
            *current = Some(name.into());
        }
        // A test run that announces itself after a build is what runs now.
        if shard.total != before { self.latest = None; }
    }

    /// How far it has got; none while nothing sure was said. `cut_short` says lines are missing from what was fed.
    pub fn read(&self, cut_short: bool) -> Option<TestProgress> {
        let shown = |current: &Option<String>| current.as_deref().map(|current| facts::cut(current, 160));
        if let Some(p) = self.latest.and_then(|unit| self.known(unit)).filter(|p| !(p.counted && cut_short) && (p.total > 0.0 || p.done > 0.0)) {
            let done = if p.total > 0.0 { p.done.min(p.total) } else { p.done }.max(0.0);
            return Some(TestProgress { done, total: p.total, failed: p.failed.min(done), current: shown(&p.current), unit: (p.unit != "tests").then(|| p.unit.into()) });
        }
        let total = self.shards.iter().map(|(_, shard)| shard.total).sum::<f64>();
        if total <= 0.0 { return None; }
        let mut done = self.shards.iter().map(|(_, shard)| shard.done.min(if shard.total > 0.0 { shard.total } else { shard.done })).sum::<f64>();
        // pytest's output is cut to head and tail, so counted letters can fall short: its own percentage is the floor.
        if let Some(percent) = self.pytest_percent { done = done.max(crate::words::js_round(percent / 100.0 * total)); }
        let failed = self.shards.iter().map(|(_, shard)| shard.failed).sum::<f64>();
        Some(TestProgress { done: done.min(total), total, failed, current: shown(&self.current), unit: None })
    }
}

/// A command's progress, from the output it has printed so far (`testProgress`).
pub(crate) fn read_output(output: &str) -> Option<TestProgress> {
    let mut reader = ProgressReader::default();
    for line in progress_lines(output) { reader.feed(&line); }
    reader.read(CUT.is_match(output))
}
