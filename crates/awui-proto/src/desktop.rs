//! The desktop shell's contract with the server (`src/shared/desktop.ts`): the
//! endpoint file a running server writes and the `/api/health` answer a shell
//! probes before it attaches.
use serde::Deserialize;

/// awui's default port: the one `--port` and `PORT` fall back to.
pub const DEFAULT_PORT: u16 = 4783;

/// The file a running server writes into its state folder so a client that has
/// the folder but not the port can find it.
pub const ENDPOINT_FILE: &str = "server.json";

/// What a live server publishes in [`ENDPOINT_FILE`].
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Endpoint {
    pub port: u16,
    #[serde(default = "default_host")]
    pub host: String,
    #[serde(default)]
    pub pid: f64,
}

fn default_host() -> String {
    "127.0.0.1".to_string()
}

/// Parse the endpoint file's body. None when it is not one, or names no usable
/// port: a stale file after a crash is expected, so the caller still probes the
/// port.
pub fn parse_endpoint(body: &str) -> Option<Endpoint> {
    let value: serde_json::Value = serde_json::from_str(body).ok()?;
    let port = value.get("port")?.as_f64()?;
    if !port.is_finite() || port.fract() != 0.0 || !(1.0..=65535.0).contains(&port) {
        return None;
    }
    Some(Endpoint {
        port: port as u16,
        host: value
            .get("host")
            .and_then(|h| h.as_str())
            .unwrap_or("127.0.0.1")
            .to_string(),
        pid: value.get("pid").and_then(serde_json::Value::as_f64).unwrap_or(0.0),
    })
}

/// `/api/health`'s answer: `ok` true and the build the server serves.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Health {
    pub ok: bool,
    pub build: String,
}

/// Parse `/api/health`'s body. None when the answer is not awui's, so a shell
/// never attaches to a stranger that happens to answer 200.
pub fn parse_health(body: &str) -> Option<Health> {
    let value: serde_json::Value = serde_json::from_str(body).ok()?;
    if !value.get("ok")?.as_bool()? {
        return None;
    }
    Some(Health {
        ok: true,
        build: value.get("build")?.as_str()?.to_string(),
    })
}
