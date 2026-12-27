//! The Awui harness's isolated provider configuration. The file belongs under its own agent dir,
//! never behind a generic provider route that could point at the user's real Pi login. Writes are
//! private temp+rename replacements. Returned key material is limited to a set/not-set flag.
//! An opted-in auth.json symlink is controlled here; its bytes are neither read nor returned.
use std::path::Path;
use serde_json::{Map, Value, json};

#[derive(Debug)]
pub struct SettingsError {
    pub status: u16,
    pub code: &'static str,
    pub message: String,
}

fn error(status: u16, code: &'static str, message: &str) -> SettingsError { SettingsError { status,code,message: message.to_string() } }

async fn read_models(agent: &Path) -> Map<String,Value> {
    tokio::fs::read_to_string(agent.join("models.json")).await.ok().and_then(|text| serde_json::from_str::<Value>(&text).ok()).and_then(|value| value.get("providers")?.as_object().cloned()).unwrap_or_default()
}

pub async fn read_config(agent: &Path, home: &Path) -> Value {
    let providers = read_models(agent).await.into_iter().map(|(name,provider)| (name,json!({"baseUrl":provider.get("baseUrl"),"api":provider.get("api"),"hasApiKey":provider.get("apiKey").and_then(Value::as_str).is_some_and(|key| !key.is_empty()),"modelOverrides":provider.get("modelOverrides")}))).collect::<Map<_,_>>();
    let linked = tokio::fs::symlink_metadata(agent.join("auth.json")).await.ok().is_some_and(|meta| meta.file_type().is_symlink());
    json!({"providers":providers,"shareAuth":linked,"piLogin":tokio::fs::metadata(home.join(".pi/agent/auth.json")).await.is_ok()})
}

async fn write_models(agent: &Path, providers: Map<String,Value>) -> Result<(),SettingsError> {
    tokio::fs::create_dir_all(agent).await.map_err(io_error)?;
    let file = agent.join("models.json");
    let temp = agent.join(format!(".models.json.{}.tmp",std::process::id()));
    let text = serde_json::to_string_pretty(&json!({"providers":providers})).map_err(|error| io_error(std::io::Error::other(error)))?;
    awui_core::state::write_private(&temp,format!("{text}\n").as_bytes()).await.map_err(io_error)?;
    tokio::fs::rename(&temp,&file).await.map_err(io_error)
}

fn io_error(source: std::io::Error) -> SettingsError { error(500,"write_failed",&source.to_string()) }

pub async fn write_config(agent: &Path, home: &Path, body: Value) -> Result<Value,SettingsError> {
    let Some(fields) = body.as_object() else { return Err(error(400,"invalid_request","Expected an object body")) };
    if fields.keys().any(|key| !matches!(key.as_str(),"providers"|"shareAuth")) { return Err(error(400,"invalid_request","Only providers and shareAuth are accepted")) }
    if let Some(share) = fields.get("shareAuth") {
        if !share.is_boolean() { return Err(error(400,"invalid_request","shareAuth must be a boolean")) }
        if share == &Value::Bool(true) { share_obstacle(agent,home).await?; }
    }
    if let Some(given) = fields.get("providers") {
        let Some(given) = given.as_object() else { return Err(error(400,"invalid_request","providers must be an object")) };
        if given.len() > 64 { return Err(error(400,"invalid_request","At most 64 providers are allowed")) }
        let prior = read_models(agent).await;
        let mut merged = Map::new();
        for (name,provider) in given {
            if name.is_empty() || name.len() > 64 { return Err(error(400,"invalid_request","Provider names are 1-64 characters")) }
            let Some(p) = provider.as_object() else { return Err(error(400,"invalid_request","Each provider must be an object")) };
            if p.keys().any(|key| !matches!(key.as_str(),"baseUrl"|"api"|"apiKey"|"modelOverrides")) { return Err(error(400,"invalid_request","Unknown provider field")) }
            let Some(url) = p.get("baseUrl").and_then(Value::as_str).filter(|url| url.len() <= 2048 && (url.starts_with("http://") || url.starts_with("https://"))) else { return Err(error(400,"invalid_request","baseUrl needs an http(s) URL")) };
            let Some(api) = p.get("api").and_then(Value::as_str).filter(|api| !api.is_empty() && api.len() <= 64) else { return Err(error(400,"invalid_request","api must be 1-64 characters")) };
            let mut next = prior.get(name).and_then(Value::as_object).cloned().unwrap_or_default();
            next.insert("baseUrl".to_string(),json!(url));
            next.insert("api".to_string(),json!(api));
            match p.get("apiKey") {
                None | Some(Value::Null) => {},
                Some(Value::String(key)) if key.len() <= 512 => { if key.is_empty() { next.remove("apiKey"); } else { next.insert("apiKey".to_string(),json!(key)); } },
                _ => return Err(error(400,"invalid_request","apiKey must be a string of at most 512 characters")),
            }
            if let Some(models) = p.get("modelOverrides") { if !models.is_object() { return Err(error(400,"invalid_request","modelOverrides must be an object")) } next.insert("modelOverrides".to_string(),models.clone()); }
            merged.insert(name.clone(),Value::Object(next));
        }
        write_models(agent,merged).await?;
    }
    match fields.get("shareAuth").and_then(Value::as_bool) {
        Some(true) => { share_login(agent,home).await?; seed_pi_providers(agent,home).await?; },
        Some(false) => unshare_login(agent).await?,
        None => {},
    }
    Ok(read_config(agent,home).await)
}

/// Refuse before either provider or symlink writes when there is nothing to link, or an isolated
/// non-empty login would be clobbered. A login conflict is never resolved by reading credentials.
async fn share_obstacle(agent: &Path, home: &Path) -> Result<(),SettingsError> {
    if !tokio::fs::metadata(home.join(".pi/agent/auth.json")).await.is_ok() { return Err(error(422,"no_pi_login","No ~/.pi/agent/auth.json to share: log into pi first, then try again")) }
    let target = agent.join("auth.json");
    let Ok(meta) = tokio::fs::symlink_metadata(&target).await else { return Ok(()) };
    if meta.file_type().is_symlink() { return Ok(()) }
    let empty = tokio::fs::read_to_string(&target).await.ok().and_then(|text| serde_json::from_str::<Value>(&text).ok()).is_some_and(|login| login.as_object().is_some_and(Map::is_empty));
    if empty { return Ok(()) }
    Err(error(409,"awui_login_conflict","The Awui harness has its own login already; remove its auth.json to share pi's instead"))
}

async fn share_login(agent: &Path, home: &Path) -> Result<(),SettingsError> {
    tokio::fs::create_dir_all(agent).await.map_err(io_error)?;
    let target = agent.join("auth.json");
    match tokio::fs::remove_file(&target).await { Ok(()) => {}, Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}, Err(error) => return Err(io_error(error)) }
    let shared = home.join(".pi").join("agent").join("auth.json");
    #[cfg(unix)]
    return tokio::fs::symlink(shared,&target).await.map_err(io_error);
    // Windows lets an ordinary account make a link only in Developer Mode.
    #[cfg(not(unix))]
    tokio::fs::symlink_file(shared,&target).await.map_err(|_| error(409,"sharing_unsupported","Sharing pi's login needs a symbolic link, which Windows allows only with Developer Mode on"))
}

async fn unshare_login(agent: &Path) -> Result<(),SettingsError> {
    let target = agent.join("auth.json");
    if !tokio::fs::symlink_metadata(&target).await.ok().is_some_and(|meta| meta.file_type().is_symlink()) { return Ok(()) }
    tokio::fs::remove_file(&target).await.map_err(io_error)?;
    awui_core::state::write_private(&target,b"{}").await.map_err(io_error)
}

async fn seed_pi_providers(agent: &Path, home: &Path) -> Result<(),SettingsError> {
    let Some(pi) = tokio::fs::read_to_string(home.join(".pi/agent/models.json")).await.ok().and_then(|text| serde_json::from_str::<Value>(&text).ok()).and_then(|value| value.get("providers")?.as_object().cloned()) else { return Ok(()) };
    if pi.is_empty() { return Ok(()) }
    let own = read_models(agent).await;
    if pi.keys().all(|name| own.contains_key(name)) { return Ok(()) }
    let mut merged = pi;
    merged.extend(own);
    write_models(agent,merged).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    struct Dir(PathBuf);
    impl Dir {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!("awui-http-settings-{}",rand::random::<u64>()));
            std::fs::create_dir_all(&root).unwrap();
            Self(root)
        }
    }
    impl Drop for Dir { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }

    fn provider(url: &str, api_key: Option<&str>) -> Value { json!({"baseUrl":url,"api":"openai-completions","apiKey":api_key}) }

    #[tokio::test]
    async fn provider_keys_never_echo_and_blank_updates_keep_them() {
        let root = Dir::new();
        let agent = root.0.join("agent");
        let home = root.0.join("home");
        let read = write_config(&agent,&home,json!({"providers":{"litellm":{"baseUrl":"http://h:1/v1","api":"openai-completions","apiKey":"sk-fixture"}}})).await.unwrap();
        assert!(!read.to_string().contains("sk-fixture"));
        assert_eq!(read["providers"]["litellm"]["hasApiKey"],true);
        let kept = write_config(&agent,&home,json!({"providers":{"litellm":provider("http://h:2/v1",None)}})).await.unwrap();
        assert_eq!(kept["providers"]["litellm"]["baseUrl"],"http://h:2/v1");
        assert_eq!(kept["providers"]["litellm"]["hasApiKey"],true);
        let cleared = write_config(&agent,&home,json!({"providers":{"litellm":provider("http://h:2/v1",Some(""))}})).await.unwrap();
        assert_eq!(cleared["providers"]["litellm"]["hasApiKey"],false);
    }

    #[tokio::test]
    async fn an_opt_in_symlink_seeds_pi_providers_but_a_login_conflict_changes_nothing() {
        let root = Dir::new();
        let agent = root.0.join("agent");
        let home = root.0.join("home");
        let pi = home.join(".pi/agent");
        std::fs::create_dir_all(&pi).unwrap();
        std::fs::write(pi.join("auth.json"),r#"{"fixture":"login"}"#).unwrap();
        std::fs::write(pi.join("models.json"),r#"{"providers":{"p":{"baseUrl":"http://h:1/v1","api":"openai-completions","apiKey":"sk-not-read","models":[{"id":"m"}]}}}"#).unwrap();
        let enabled = write_config(&agent,&home,json!({"shareAuth":true})).await.unwrap();
        assert_eq!(enabled["shareAuth"],true);
        assert!(!enabled.to_string().contains("sk-not-read"));
        #[cfg(unix)] assert!(std::fs::symlink_metadata(agent.join("auth.json")).unwrap().file_type().is_symlink());
        let raw: Value = serde_json::from_str(&std::fs::read_to_string(agent.join("models.json")).unwrap()).unwrap();
        assert!(raw["providers"]["p"]["models"].is_array());
        std::fs::remove_file(agent.join("auth.json")).unwrap();
        std::fs::write(agent.join("auth.json"),r#"{"own":"not-empty"}"#).unwrap();
        let before = std::fs::read_to_string(agent.join("auth.json")).unwrap();
        let failed = write_config(&agent,&home,json!({"shareAuth":true})).await.unwrap_err();
        assert_eq!(failed.code,"awui_login_conflict");
        assert_eq!(std::fs::read_to_string(agent.join("auth.json")).unwrap(),before);
    }

    #[tokio::test]
    async fn pi_fields_survive_updates_but_untrusted_shapes_cannot_set_them() {
        let root = Dir::new();
        let agent = root.0.join("agent");
        let home = root.0.join("home");
        write_config(&agent,&home,json!({"providers":{"p":{"baseUrl":"http://h:1/v1","api":"openai-completions","modelOverrides":{"m":{"contextWindow":10}}}}})).await.unwrap();
        write_config(&agent,&home,json!({"providers":{"p":provider("http://h:2/v1",None)}})).await.unwrap();
        let raw: Value = serde_json::from_str(&std::fs::read_to_string(agent.join("models.json")).unwrap()).unwrap();
        assert_eq!(raw["providers"]["p"]["modelOverrides"]["m"]["contextWindow"],10);
        let err = write_config(&agent,&home,json!({"providers":{"p":{"baseUrl":"http://h:3/v1","api":"x","models":[{"id":"injected"}]}}})).await.unwrap_err();
        assert_eq!(err.status,400);
    }
}
