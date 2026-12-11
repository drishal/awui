//! The owner-side mesh configuration boundary. Core retains the raw YAML node without knowing
//! mesh types; this composing crate validates it, preserving the config loader's usual errors.
//! No function here starts a mesh service or changes linked-computer configuration.
use std::path::Path;

use awui_core::user_config::{ReadUserConfig, UserConfigError, read_user_config as read_raw_user_config};
use awui_mesh::config::{MeshFileConfig, parse_mesh};
use serde_norway::Value;

/// Validate a core-read settings record and type its mesh block for the owning mesh routes.
pub fn resolve_mesh(raw: &ReadUserConfig) -> Result<Option<MeshFileConfig>, UserConfigError> {
    parse_mesh(raw.config.mesh.as_ref().unwrap_or(&Value::Null))
        .map_err(|error| UserConfigError(format!("{}: mesh: {error}", raw.file.display())))
}

/// The server owner's full settings loader: core's raw config plus HTTP-owned mesh validation.
/// Non-mesh checks stay in core, and this returns the same `ReadUserConfig` the callers retain.
pub fn read_user_config(dir: Option<&Path>) -> Result<Option<ReadUserConfig>, UserConfigError> {
    let raw = read_raw_user_config(dir)?;
    if let Some(read) = &raw {
        resolve_mesh(read)?;
    }
    Ok(raw)
}

// Core's settings loader deliberately accepts a core-only read; this proves testing the real
// owner-facing path above, not merely `resolve_mesh` on an unchecked record.
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_owner_loader_types_mesh_and_preserves_its_source_path_and_other_settings() {
        let dir = std::env::temp_dir().join(format!("awui-mesh-config-{}", rand::random::<u64>()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("config.yml");
        std::fs::write(&file, "mesh:\n  enabled: true\n  listen:\n    host: '127.0.0.1'\n  peers:\n    - name: lab\n      tls: '127.0.0.1:4784'\n  policies:\n    workspace:\n      roots: [~/code]\n").unwrap();
        let raw = resolve_mesh(&read_raw_user_config(Some(&dir)).unwrap().unwrap()).unwrap().unwrap();
        assert_eq!(raw.enabled, Some(true));
        assert_eq!(raw.listen.unwrap().host, "127.0.0.1");
        assert_eq!(raw.peers[0].name, "lab");
        assert!(raw.policies.contains_key("workspace"));

        let read = read_user_config(Some(&dir)).unwrap().unwrap();
        assert_eq!(read.file, file);
        assert!(!read.tightened);
        let mesh = resolve_mesh(&read).unwrap().unwrap();
        assert!(mesh.policies.contains_key("workspace"));
        assert_eq!(mesh.peers[0].tls.as_deref(), Some("127.0.0.1:4784"));
        assert!(read_user_config(None).unwrap().is_none());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn malformed_mesh_is_refused_with_the_previous_exact_diagnostic() {
        let dir = std::env::temp_dir().join(format!("awui-mesh-config-invalid-{}", rand::random::<u64>()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("config.yml");
        std::fs::write(&file, "mesh:\n  listen:\n    host: 'bad host'\n").unwrap();
        // Moving validation out of core is deliberate and only raw parsing changed.
        let raw = read_raw_user_config(Some(&dir)).unwrap().unwrap();
        assert!(raw.config.mesh.is_some());
        let expected = format!("{}: mesh: mesh.listen.host is not a hostname or IP address", file.display());
        assert_eq!(resolve_mesh(&raw).unwrap_err().0, expected);
        assert_eq!(read_user_config(Some(&dir)).unwrap_err().0, expected);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
