//! Mesh policy parsing and target-side decisions. There is no execution capability.
//! A configured entry is merged over its built-in, or `none` for a new name.
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::{Component, Path, PathBuf}};
use serde_json::Value;

pub const CAPS: [&str; 6] = ["discover", "task.run", "task.approve", "fs.read", "fs.write", "term.open"];
pub const CEILINGS: [&str; 3] = ["read-only", "default", "auto-edit"];
pub const DEFAULT_MAX_FILE_BYTES: usize = 50 * 1024 * 1024;
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct RawPolicy {
    #[serde(default)] pub caps: Option<Vec<String>>, #[serde(default)] pub ask: Option<Vec<String>>, #[serde(default)] pub roots: Option<Vec<String>>, #[serde(default)] pub harnesses: Option<Vec<String>>,
    #[serde(default)] pub permission_ceiling: Option<String>, #[serde(default)] pub max_tasks: Option<usize>, #[serde(default)] pub max_file_bytes: Option<usize>, #[serde(default)] pub approvals_at: Option<String>,
}
#[derive(Debug, Clone, PartialEq)]
pub struct Policy { pub caps: Vec<String>, pub ask: Vec<String>, pub roots: Vec<String>, pub harnesses: Vec<String>, pub permission_ceiling: String, pub max_tasks: usize, pub max_file_bytes: usize, pub approvals_at: String }
#[derive(Debug, Clone, PartialEq)] pub enum Decision { Allow, Ask(String), Deny(String) }
fn base(name: &str) -> Policy {
    let (caps, ask, ceiling, tasks, at) = match name {
        "worker" => (vec!["discover", "task.run", "task.approve", "fs.read"], vec!["fs.write", "term.open"], "auto-edit", 4, "origin"),
        "peer" => (vec!["discover"], vec!["task.run", "fs.read", "fs.write", "term.open"], "read-only", 2, "target"),
        _ => (vec![], vec![], "read-only", 1, "target"),
    };
    Policy { caps: caps.into_iter().map(str::to_string).collect(), ask: ask.into_iter().map(str::to_string).collect(), roots: vec![], harnesses: if name == "none" { vec![] } else { vec!["pi".into(), "claude".into(), "codex".into()] }, permission_ceiling: ceiling.into(), max_tasks: tasks, max_file_bytes: DEFAULT_MAX_FILE_BYTES, approvals_at: at.into() }
}
fn unique(values: Vec<String>) -> Vec<String> { let mut out = values; out.sort(); out.dedup(); out }
fn merge(name: &str, raw: &RawPolicy) -> Policy {
    let base = base(name);
    let ask = raw.ask.clone().map_or_else(|| base.ask.clone(), unique);
    let caps = raw.caps.clone().map_or_else(|| base.caps.clone(), unique).into_iter().filter(|cap| !ask.contains(cap)).collect();
    Policy { caps, ask,
        roots: raw.roots.clone().map_or_else(|| base.roots.clone(), unique), harnesses: raw.harnesses.clone().map_or_else(|| base.harnesses.clone(), unique),
        permission_ceiling: raw.permission_ceiling.clone().unwrap_or(base.permission_ceiling), max_tasks: raw.max_tasks.unwrap_or(base.max_tasks), max_file_bytes: raw.max_file_bytes.unwrap_or(base.max_file_bytes), approvals_at: raw.approvals_at.clone().unwrap_or(base.approvals_at) }
}
pub fn resolve_policies(raw: &BTreeMap<String, RawPolicy>) -> Result<BTreeMap<String, Policy>, String> {
    let mut result = BTreeMap::from([("none".to_string(), base("none")), ("worker".to_string(), base("worker")), ("peer".to_string(), base("peer"))]);
    for (name, policy) in raw {
        if name == "none" { return Err("The built-in mesh policy \"none\" cannot be overridden".into()) }
        result.insert(name.clone(), merge(name, policy));
    }
    Ok(result)
}
pub fn decide(policy: &Policy, cap: &str) -> Decision {
    if policy.caps.iter().any(|allowed| allowed == cap) { Decision::Allow }
    else if policy.ask.iter().any(|allowed| allowed == cap) { Decision::Ask(policy.approvals_at.clone()) }
    else { Decision::Deny(format!("The policy allows no \"{cap}\"")) }
}
pub fn clamp_ceiling<'a>(policy: &'a Policy, requested: Option<&'a str>) -> &'a str {
    match requested {
        Some(want) if CEILINGS.iter().position(|ceiling| *ceiling == want).is_some_and(|want| want <= CEILINGS.iter().position(|ceiling| *ceiling == policy.permission_ceiling).unwrap_or(0)) => want,
        _ => &policy.permission_ceiling,
    }
}
pub fn harness_allowed(policy: &Policy, harness_id: &str) -> bool { policy.harnesses.iter().any(|allowed| allowed == harness_id) }
pub fn check_hops(hops: u32, max_hops: u32) -> bool { hops < max_hops }
#[derive(Debug, PartialEq)] pub enum RootResolution { Allowed { real: PathBuf, root: PathBuf }, Refused(String) }
/// Resolve a request against configured roots without a string-prefix shortcut.
/// Paths that do not exist yet use the nearest existing real ancestor.
pub fn resolve_in_roots(policy: &Policy, requested: &Path, home: &Path) -> RootResolution {
    if policy.roots.is_empty() { return RootResolution::Refused("The policy grants no roots, so no filesystem access".into()) }
    if requested.components().any(|component| matches!(component, Component::ParentDir)) { return RootResolution::Refused("The requested path climbs out with '..'".into()) }
    if requested.as_os_str().as_encoded_bytes().contains(&0) { return RootResolution::Refused("The requested path contains a NUL byte".into()) }
    let absolute = expand_path(requested, home);
    if !absolute.is_absolute() { return RootResolution::Refused("A requested path must be absolute or start with ~".into()) }
    let real_roots = policy.roots.iter().map(|root| expand_path(Path::new(root), home)).filter_map(|root| std::fs::canonicalize(root).ok()).collect::<Vec<_>>();
    if real_roots.is_empty() { return RootResolution::Refused("No configured root exists on this machine".into()) }
    let mut current = absolute.clone(); let mut tail = Vec::new();
    let existing = loop {
        if let Ok(real) = std::fs::canonicalize(&current) { break real }
        let Some(name) = current.file_name() else { return RootResolution::Refused("The requested path does not resolve".into()) };
        tail.push(name.to_owned());
        if !current.pop() { return RootResolution::Refused("The requested path does not resolve".into()) }
    };
    let real = tail.iter().rev().fold(existing, |path, name| path.join(name));
    match real_roots.into_iter().find(|root| real.starts_with(root)) {
        Some(root) => RootResolution::Allowed { real, root },
        None => RootResolution::Refused("The requested path is outside the policy's roots".into()),
    }
}
fn expand_path(path: &Path, home: &Path) -> PathBuf {
    if path == Path::new("~") { return home.to_path_buf() }
    if let Ok(tail) = path.strip_prefix("~/") { home.join(tail) } else { path.to_path_buf() }
}
pub fn get_limit(body: &Value) -> Option<usize> { body.get("maxFileBytes")?.as_u64().map(|value| value as usize) }
#[cfg(test)] mod tests {
    use super::*;
    #[test] fn merges_and_refuses_none() {
        let map = resolve_policies(&BTreeMap::new()).unwrap();
        assert_eq!(map["worker"].max_tasks, 4); assert_eq!(decide(&map["worker"], "fs.read"), Decision::Allow);
        assert_eq!(decide(&map["worker"], "fs.write"), Decision::Ask("origin".into())); assert_eq!(map["peer"].permission_ceiling, "read-only");
        assert_eq!(resolve_policies(&BTreeMap::from([("none".into(), RawPolicy::default())])).unwrap_err(), "The built-in mesh policy \"none\" cannot be overridden");
        let configured = resolve_policies(&BTreeMap::from([("worker".into(), RawPolicy { caps: Some(vec!["fs.write".into(), "fs.write".into(), "discover".into()]), ask: None, roots: Some(vec!["~/code".into()]), harnesses: Some(vec!["pi".into()]), permission_ceiling: Some("read-only".into()), max_tasks: Some(2), approvals_at: Some("both".into()), ..Default::default() })])).unwrap();
        assert_eq!(configured["worker"].caps, ["discover"], "a duplicated capability is ask only");
        assert_eq!(configured["worker"].ask, ["fs.write", "term.open"]);
        assert_eq!(configured["worker"].roots, ["~/code"]);
        assert_eq!(configured["worker"].approvals_at, "both");
        let cleared = resolve_policies(&BTreeMap::from([("worker".into(), RawPolicy { ask: Some(vec![]), ..Default::default() })])).unwrap();
        assert_eq!(cleared["worker"].ask, [] as [&str; 0], "explicitly empty ask overrides inheritance");
    }
    #[test] fn clamps_and_requires_real_roots() {
        assert_eq!(clamp_ceiling(&base("worker"), Some("read-only")), "read-only");
        assert_eq!(clamp_ceiling(&base("peer"), Some("auto-edit")), "read-only");
        let root = std::env::temp_dir().join(format!("awui-policy-{}", rand::random::<u64>())); std::fs::create_dir_all(&root).unwrap();
        let mut policy = base("worker"); policy.roots.push(root.to_string_lossy().into());
        assert!(matches!(resolve_in_roots(&policy, &root.join("nested/future.txt"), Path::new("/home/example")), RootResolution::Allowed { .. }));
        assert!(matches!(resolve_in_roots(&policy, &root.join(".."), Path::new("/home/example")), RootResolution::Refused(_)));
        assert!(matches!(resolve_in_roots(&policy, Path::new("/elsewhere"), Path::new("/home/example")), RootResolution::Refused(_)));
        std::fs::remove_dir_all(root).unwrap();
    }
}
