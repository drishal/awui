//! Whether a harness's CLI is on this computer and which version it is, asked with the one command every CLI answers:
//! `--version`. It opens no session, calls no model, and reads no account.
use std::path::Path;
use std::time::Duration;

use crate::types::HarnessStatus;

const LIMIT: Duration = Duration::from_secs(15);

/// `versionLabel` in the reference: the first version or release date, the full line kept apart.
pub fn label(raw: &str) -> (String, Option<String>) {
    let line = raw.trim().split('\n').next().unwrap_or_default().trim().to_string();
    let number = find_token(&line, true);
    let date = find_token(&line, false);
    let placeholder = number.as_ref().is_some_and(|number| number.split('.').all(|part| part.chars().all(|c| c == '0')));
    let version = match number {
        Some(number) if !(placeholder && date.is_some()) => number,
        _ => date.or(number).unwrap_or_else(|| line.clone()),
    };
    if version.is_empty() || version == line { (line, None) } else { (version, Some(line)) }
}

/// A version token (`v1.2.3`, after a space, bracket or slash) or a release date (`2026.9.24`).
fn find_token(line: &str, version: bool) -> Option<String> {
    let bytes: Vec<char> = line.chars().collect();
    for start in 0..bytes.len() {
        let boundary = start == 0 || matches!(bytes[start - 1], ' ' | '(' | '/') || (version && bytes[start] == 'v');
        if !boundary { continue }
        let mut at = start;
        if version && bytes[at] == 'v' { at += 1 }
        let rest: String = bytes[at..].iter().collect();
        let digits: String = rest.chars().take_while(|c| c.is_ascii_digit() || *c == '.' || *c == '-').collect();
        let parts: Vec<&str> = digits.split('.').collect();
        let ok = if version { parts.len() >= 2 && parts[0].chars().all(|c| c.is_ascii_digit()) } else { parts.len() == 3 && parts[0].len() == 4 };
        if !ok { continue }
        let after = bytes.get(at + digits.chars().count());
        if after.is_some_and(|next| !matches!(next, ' ' | ')' | '·' | ',' | '\n')) { continue }
        return Some(digits)
    }
    None
}

/// Put what `program --version` says on a harness's row. `missing` is the reason shown when the program is not here.
/// One that is here but fails keeps its own first line, which says more than "not installed" would.
pub fn probe(mut row: HarnessStatus, program: &str, prefix: &[String], env: Vec<(String, String)>, missing: &str) -> HarnessStatus {
    let refuse = |mut row: HarnessStatus, reason: String| { row.available = false; row.version = None; row.version_detail = None; row.reason = Some(reason); row };
    if !awui_core::setup::installed(program, &env) { return refuse(row, missing.to_string()); }
    let args: Vec<String> = prefix.iter().cloned().chain(["--version".to_string()]).collect();
    match awui_core::process::bounded_with_environment(Path::new(program), &args, LIMIT, env) {
        Ok(output) if output.status.success() => {
            let said = String::from_utf8_lossy(&output.stdout);
            let (version, detail) = label(said.trim().trim_start_matches("omp/"));
            row.available = true;
            row.version = (!version.is_empty()).then_some(version);
            row.version_detail = detail;
            row
        }
        Ok(output) => {
            let said = String::from_utf8_lossy(&output.stderr);
            let line: String = said.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or("it gave no reason").chars().take(300).collect();
            let name = Path::new(program).file_name().map_or(program.into(), |name| name.to_string_lossy());
            refuse(row, format!("`{name} --version` failed: {line}"))
        }
        Err(reason) => refuse(row, reason),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_version_line_keeps_its_short_form_and_the_whole_line_apart() {
        assert_eq!(label("v1.2.3 (abc)"), ("1.2.3".to_string(), Some("v1.2.3 (abc)".to_string())));
        assert_eq!(label("0.0.0 (2026.9.24)"), ("2026.9.24".to_string(), Some("0.0.0 (2026.9.24)".to_string())));
        assert_eq!(label("Hermes Agent v2.0.0 (2026.9.24)"), ("2.0.0".to_string(), Some("Hermes Agent v2.0.0 (2026.9.24)".to_string())));
    }

    #[cfg(unix)]
    #[test]
    fn a_program_is_missing_broken_or_here_with_its_version() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("awui-version-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let script = |name: &str, body: &str| {
            let file = dir.join(name);
            std::fs::write(&file, format!("#!/bin/sh\n{body}\n")).unwrap();
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
            file.to_string_lossy().to_string()
        };
        let row = || { use crate::types::Adapter; crate::fake::FakeAdapter::new(Some("fake"), Some("Fake")).provisional_status() };
        let ask = |program: &str| probe(row(), program, &[], awui_core::platform::environment().into_iter().collect(), "not here");

        let here = ask(&script("here", "echo omp/19.8.9"));
        assert!(here.available);
        assert_eq!(here.version.as_deref(), Some("19.8.9"));
        let named = ask(&script("named", "echo 'opencode v2.6.7'"));
        assert_eq!((named.version.as_deref(), named.version_detail.as_deref()), (Some("2.6.7"), Some("opencode v2.6.7")));
        let broken = ask(&script("broken", "echo 'needs node 22' >&2; exit 1"));
        assert!(!broken.available);
        assert!(broken.reason.unwrap().ends_with("failed: needs node 22"));
        let gone = ask(&dir.join("gone").to_string_lossy());
        assert_eq!((gone.available, gone.reason.as_deref()), (false, Some("not here")));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
