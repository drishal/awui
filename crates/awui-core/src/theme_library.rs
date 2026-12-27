//! The editable base16/base24 library beside config.yml (`src/server/theme-library.ts`).
//! Parsing and contrast math stay in `theme`; this module owns file and error semantics.
use std::path::{Path, PathBuf};
use std::collections::{BTreeMap, HashSet};
#[cfg(unix)]
use std::io::Write;

use serde_json::Value;

use crate::theme::{self, MAX_THEME_BYTES, Polarity, Scheme, ThemeError};

pub const MAX_THEMES: usize = 100;
const MAX_LISTED: usize = 200;

/// The client never receives arbitrary YAML: every write is a parsed safe scheme.
pub struct ThemeLibrary { dir: Option<PathBuf> }

#[derive(Debug)]
pub struct LibraryError { pub status: u16, pub code: &'static str, pub message: String }
impl LibraryError {
    fn new(status: u16, code: &'static str, message: impl Into<String>) -> Self { Self { status, code, message: message.into() } }
}

pub type Result<T> = std::result::Result<T, LibraryError>;

impl ThemeLibrary {
    pub fn new(dir: Option<PathBuf>) -> Self { Self { dir } }
    pub fn writable(&self) -> bool { self.dir.is_some() }

    /// `.yml` wins over `.yaml`; unrelated file names never become theme ids.
    fn files(&self) -> BTreeMap<String, PathBuf> {
        let mut files = BTreeMap::new();
        let Some(dir) = &self.dir else { return files };
        let Ok(entries) = std::fs::read_dir(dir) else { return files };
        let mut names = entries.filter_map(|entry| entry.ok().map(|entry| entry.file_name().to_string_lossy().into_owned())).collect::<Vec<_>>();
        names.sort();
        for name in names {
            let Some(id) = name.strip_suffix(".yml").or_else(||name.strip_suffix(".yaml")).filter(|id| valid_id(id)) else { continue };
            if !files.contains_key(id) || name.ends_with(".yml") { files.insert(id.to_string(), dir.join(name)); }
            if files.len() >= MAX_LISTED { break }
        }
        files
    }

    fn entry(&self, id: Option<&str>, file: &Path, read_only: bool) -> Value {
        let symlink = std::fs::symlink_metadata(file).map(|meta|meta.file_type().is_symlink()).unwrap_or(false);
        let read_only = read_only || symlink || std::fs::metadata(file).map(|meta|meta.permissions().readonly()).unwrap_or(false);
        let parsed = std::fs::metadata(file).ok().filter(|meta|meta.is_file()).and_then(|meta| {
            if meta.len() > MAX_THEME_BYTES { return Some(Err(ThemeError("the file is larger than 64 KB".to_string()))); }
            std::fs::read_to_string(file).ok().map(|text|theme::parse_scheme(&text))
        });
        match parsed {
            Some(Ok(scheme)) => theme_value(id, &scheme, read_only),
            _ => {
                let problem = match parsed { Some(Err(error)) => error.0, _ => "the file is not readable".to_string() };
                serde_json::json!({"id":id,"name":id.unwrap_or("theme.yml"),"polarity":"dark","palette":{},"vars":{},"themeColor":null,"fonts":{},"readOnly":read_only,"problem":problem})
            }
        }
    }

    /// Every library entry, including a broken file whose owner may remove it.
    pub fn list(&self) -> Vec<Value> {
        let mut themes = self.files().into_iter().map(|(id,file)|self.entry(Some(&id),&file,false)).collect::<Vec<_>>();
        themes.sort_by(|a,b|a["name"].as_str().unwrap_or("").cmp(b["name"].as_str().unwrap_or("")).then_with(||a["id"].as_str().unwrap_or("").cmp(b["id"].as_str().unwrap_or(""))));
        themes
    }

    /// theme.yml is listed first, but remains read-only here whatever its filesystem mode is.
    pub fn file_entry(&self, file: &Path, explicit: bool) -> Option<Value> {
        let metadata = std::fs::metadata(file).ok();
        if !explicit && metadata.is_none() { return None }
        Some(self.entry(None,file,true))
    }

    fn folder(&self) -> Result<&Path> { self.dir.as_deref().ok_or_else(||LibraryError::new(409,"no_theme_folder","This server has no config folder (AWUI_CONFIG_DIR is empty), so it keeps no themes")) }

    fn get(&self, id: &str) -> Result<(PathBuf, Value)> {
        if !valid_id(id) { return Err(LibraryError::new(404,"no_theme",format!("There is no theme \"{id}\" in the theme library"))) }
        let file = self.files().get(id).cloned().ok_or_else(||LibraryError::new(404,"no_theme",format!("There is no theme \"{id}\" in the theme library")))?;
        let value = self.entry(Some(id),&file,false);
        Ok((file,value))
    }

    fn scheme_from_value(body: &Value, update: bool) -> Result<Scheme> {
        let Some(map) = body.as_object() else { return Err(LibraryError::new(400,"invalid_request","Expected an object body")) };
        let allowed = ["name","variant","palette","fonts","id"];
        if map.keys().any(|key|!allowed.contains(&key.as_str())) || update && map.contains_key("id") { return Err(LibraryError::new(400,"invalid_request","Unrecognized theme field")); }
        let Some(name) = map.get("name").and_then(Value::as_str).map(str::trim).filter(|name|!name.is_empty()&&name.chars().count()<=60) else { return Err(LibraryError::new(400,"invalid_request","name: 1-60 characters are required")) };
        let variant = map.get("variant").and_then(Value::as_str);
        let Some(polarity) = (match variant { Some("dark")=>Some(Polarity::Dark),Some("light")=>Some(Polarity::Light),_=>None }) else { return Err(LibraryError::new(400,"invalid_request","variant: dark or light is required")) };
        let Some(palette) = map.get("palette").and_then(Value::as_object).filter(|palette|(16..=24).contains(&palette.len())) else { return Err(LibraryError::new(400,"invalid_request","palette: 16-24 colours are required")) };
        let mut colors = std::collections::BTreeMap::new();
        for (key,value) in palette {
            if !valid_palette_key(key) { return Err(LibraryError::new(400,"invalid_request",format!("Unknown palette key {key}"))) }
            let Some(color) = value.as_str().and_then(valid_color) else { return Err(LibraryError::new(400,"invalid_request","a colour is 6-digit hex")) };
            colors.insert(key.clone(),color);
        }
        for key in theme::base16_keys() { if !colors.contains_key(&key) { return Err(LibraryError::new(400,"bad_theme",format!("Not a base16 or base24 scheme: missing {key}"))) } }
        let mut fonts_sans=None; let mut fonts_mono=None;
        if let Some(fonts)=map.get("fonts") {
            let Some(fonts)=fonts.as_object().filter(|fonts|fonts.keys().all(|key|matches!(key.as_str(),"sans"|"mono"))) else { return Err(LibraryError::new(400,"invalid_request","fonts: sans and mono only")) };
            for (key,target) in [("sans",&mut fonts_sans),("mono",&mut fonts_mono)] {
                if let Some(value)=fonts.get(key).filter(|value|!value.is_null()) {
                    let Some(value)=value.as_str().filter(|value|valid_font(value)) else { return Err(LibraryError::new(400,"invalid_request","a font name is letters, digits, spaces, and dashes")) };
                    *target=Some(value.to_string());
                }
            }
        }
        Ok(Scheme{name:theme::clean_scheme_name(name),polarity,palette:colors,fonts_sans,fonts_mono})
    }

    /// The upload and editor paths both finish by parsing the exact YAML to be stored.
    pub fn create(&self, body: &Value) -> Result<Value> {
        let dir = self.folder()?;
        let (scheme,preferred) = if body.get("yaml").is_some() {
            let Some(map) = body.as_object().filter(|map|map.keys().all(|key|matches!(key.as_str(),"yaml"|"id"))) else { return Err(LibraryError::new(400,"invalid_request","yaml and id only")) };
            let Some(text) = map.get("yaml").and_then(Value::as_str).filter(|text|!text.is_empty()&&text.len()<=MAX_THEME_BYTES as usize) else { return Err(LibraryError::new(400,"invalid_request","yaml: 1-65536 bytes are required")) };
            let scheme = theme::parse_scheme(text).map_err(|error|LibraryError::new(400,"bad_theme",format!("Not a base16 or base24 scheme: {}",error.0)))?;
            (scheme,map.get("id").and_then(Value::as_str))
        } else {
            let preferred=body.get("id").and_then(Value::as_str);
            (Self::scheme_from_value(body,false)?,preferred)
        };
        if let Some(id)=preferred { if !valid_id(id) { return Err(LibraryError::new(400,"bad_theme_id","A theme id is lower-case letters, digits, and dashes")) } }
        let files=self.files();
        if files.len()>=MAX_THEMES { return Err(LibraryError::new(409,"too_many_themes",format!("The theme library holds at most {MAX_THEMES} themes: remove one first"))) }
        if preferred.is_some_and(|id|files.contains_key(id)) { return Err(LibraryError::new(409,"theme_exists",format!("There is already a theme \"{}\"",preferred.unwrap_or_default()))) }
        let id=preferred.map(str::to_string).unwrap_or_else(||slug(&scheme.name,&files.keys().map(String::as_str).collect::<HashSet<_>>()));
        std::fs::create_dir_all(dir).map_err(|error|LibraryError::new(500,"theme_store_failed",error.to_string()))?;
        // The themes folder sits beside config.yml in the user's own settings, so it is private (the reference's mkdir 0o700), whatever the umask was.
        #[cfg(unix)] {use std::os::unix::fs::PermissionsExt;let _=std::fs::set_permissions(dir,std::fs::Permissions::from_mode(0o700));}
        let target=dir.join(format!("{id}.yml"));
        let temp=dir.join(format!(".{id}.{}.tmp",std::process::id()));
        write_private(&temp,scheme_yaml(&scheme).as_bytes()).map_err(|error|LibraryError::new(500,"theme_store_failed",error.to_string()))?;
        // Hard-linking, rather than renaming, preserves create-if-absent across concurrent writers.
        match std::fs::hard_link(&temp,&target) {
            Ok(())=>{let _=std::fs::remove_file(temp);Ok(self.get(&id)?.1)},
            Err(error) if error.kind()==std::io::ErrorKind::AlreadyExists=>{let _=std::fs::remove_file(temp);Err(LibraryError::new(409,"theme_exists",format!("There is already a theme \"{id}\"")))},
            Err(error)=>{let _=std::fs::remove_file(temp);Err(LibraryError::new(500,"theme_store_failed",error.to_string()))},
        }
    }

    pub fn update(&self, id: &str, body: &Value) -> Result<Value> {
        self.folder()?;
        let (target,existing)=self.get(id)?;
        if existing["readOnly"].as_bool()==Some(true) { return Err(LibraryError::new(409,"theme_read_only","This theme's file is not writable here (home-manager links it): change it where it is made")) }
        let scheme=Self::scheme_from_value(body,true)?;
        let dir=target.parent().ok_or_else(||LibraryError::new(500,"theme_store_failed","Theme has no parent folder"))?;
        let temp=dir.join(format!(".{id}.{}.tmp",std::process::id()));
        write_private(&temp,scheme_yaml(&scheme).as_bytes()).map_err(|error|LibraryError::new(500,"theme_store_failed",error.to_string()))?;
        std::fs::rename(&temp,&target).map_err(|error|{let _=std::fs::remove_file(&temp);LibraryError::new(500,"theme_store_failed",error.to_string())})?;
        Ok(self.get(id)?.1)
    }

    pub fn remove(&self,id:&str)->Result<Value>{
        self.folder()?;let (file,existing)=self.get(id)?;
        if existing["readOnly"].as_bool()==Some(true){return Err(LibraryError::new(409,"theme_read_only","This theme's file is not writable here (home-manager links it): remove it where it is made"))}
        let yaml=std::fs::read_to_string(&file).ok().and_then(|text|theme::parse_scheme(&text).ok().map(|scheme|scheme_yaml(&scheme))).unwrap_or_default();
        std::fs::remove_file(file).map_err(|error|LibraryError::new(500,"theme_store_failed",error.to_string()))?;
        Ok(serde_json::json!({"id":id,"yaml":yaml}))
    }

    pub fn read(&self,id:&str)->Result<String>{
        self.folder()?;let (_,existing)=self.get(id)?;
        if let Some(problem)=existing.get("problem").and_then(Value::as_str){return Err(LibraryError::new(422,"theme_unusable",format!("This theme cannot be used: {problem}")))}
        let scheme=Self::scheme_from_value(&serde_json::json!({"name":existing["name"],"variant":existing["polarity"],"palette":existing["palette"],"fonts":existing["fonts"]}),true)?;
        Ok(scheme_yaml(&scheme))
    }
}

fn write_private(file: &Path, bytes: &[u8]) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{OpenOptionsExt,PermissionsExt};
        let mut output=std::fs::OpenOptions::new().create_new(true).write(true).mode(0o600).open(file)?;
        output.write_all(bytes)?; output.flush()?;
        std::fs::set_permissions(file,std::fs::Permissions::from_mode(0o600))
    }
    #[cfg(not(unix))]
    std::fs::write(file,bytes)
}

/// The slug is a file name, not a URL supplied by the client.
pub fn valid_id(id:&str)->bool{
    !id.is_empty()&&id.len()<=63&&id.starts_with(|c:char|c.is_ascii_lowercase()||c.is_ascii_digit())&&id.bytes().all(|b|b.is_ascii_lowercase()||b.is_ascii_digit()||b==b'-')
}
fn valid_palette_key(key:&str)->bool{
    (key.len()==6&&key.starts_with("base0")&&key[5..].chars().all(|c|c.is_ascii_digit()||('A'..='F').contains(&c))) || (key.len()==6&&key.starts_with("base1")&&key[5..].chars().all(|c|('0'..='7').contains(&c)))
}
fn valid_color(raw:&str)->Option<String>{
    let hex=raw.strip_prefix('#').unwrap_or(raw);
    (hex.len()==6&&hex.bytes().all(|b|b.is_ascii_hexdigit())).then(||format!("#{}",hex.to_ascii_lowercase()))
}
fn valid_font(value:&str)->bool{!value.is_empty()&&value.len()<=64&&value.bytes().all(|b|b.is_ascii_alphanumeric()||b==b' '||b==b'-')}
/// The id comes from the scheme name (`themeSlug`): NFKD-folded, so an accented
/// name slugs to its base letters, and a name of only marks becomes "theme".
fn slug(name:&str,taken:&HashSet<&str>)->String{
    let mut base=String::new();let mut dash=false;
    for ch in nfkd(&name.to_lowercase()).chars(){
        if ch.is_ascii_alphanumeric(){base.push(ch);dash=false}else if !base.is_empty()&&!dash{base.push('-');dash=true}
    }
    let base=base.trim_end_matches('-').chars().take(56).collect::<String>().trim_end_matches('-').to_string();let base=if base.is_empty(){"theme".to_string()}else{base};
    if !taken.contains(base.as_str()){return base}
    (2..).map(|n|format!("{base}-{n}")).find(|id|!taken.contains(id.as_str())).unwrap_or(base)
}

/// NFKD's compatibility foldings for the letters a scheme name plausibly carries,
/// without a dependency (`src/web/instance-draft.ts`'s own fold): each accented
/// letter decomposes into its base plus a combining mark, which is not a slug
/// character and folds into the dash run like any other.
fn nfkd(name:&str)->String{
    name.chars().flat_map(|ch|match ch{
        'é'|'è'|'ê'|'ë'=>vec!['e','\u{301}'],
        'á'|'à'|'â'|'ä'=>vec!['a','\u{301}'],
        'í'|'ì'|'î'|'ï'=>vec!['i','\u{301}'],
        'ó'|'ò'|'ô'|'ö'=>vec!['o','\u{301}'],
        'ú'|'ù'|'û'|'ü'=>vec!['u','\u{301}'],
        'ñ'=>vec!['n','\u{301}'],
        'ç'=>vec!['c','\u{327}'],
        other=>vec![other],
    }).collect()
}
fn theme_value(id:Option<&str>,scheme:&Scheme,read_only:bool)->Value{
    let info=theme::scheme_info(scheme,&|_|{});
    serde_json::json!({"id":id,"name":scheme.name,"polarity":scheme.polarity.as_str(),"palette":scheme.palette,"vars":info.vars.into_iter().collect::<BTreeMap<_,_>>(),"themeColor":info.theme_color,"fonts":{"sans":scheme.fonts_sans,"mono":scheme.fonts_mono},"readOnly":read_only})
}

/// Normalized YAML: no unknown keys, aliases, or raw markup reaches config or export.
pub fn scheme_yaml(scheme:&Scheme)->String{
    let system=if scheme.palette.keys().any(|key|key.starts_with("base1")){"base24"}else{"base16"};
    let mut lines=vec![format!("system: \"{system}\""),format!("name: \"{}\"",if scheme.name.is_empty(){"Custom"}else{&scheme.name}),format!("variant: \"{}\"",scheme.polarity.as_str()),"palette:".to_string()];
    for (key,color) in &scheme.palette{lines.push(format!("  {key}: \"{color}\""))}
    let fonts=[("sans",scheme.fonts_sans.as_ref()),("mono",scheme.fonts_mono.as_ref())].into_iter().filter_map(|(key,value)|value.filter(|value|valid_font(value)).map(|value|(key,value))).collect::<Vec<_>>();
    if !fonts.is_empty(){lines.push("fonts:".into());for (key,value) in fonts{lines.push(format!("  {key}: \"{value}\""))}}
    format!("{}\n",lines.join("\n"))
}

#[cfg(test)]
mod tests{
    use super::*;
    fn scheme()->Scheme{Scheme{name:"Test Theme".into(),polarity:Polarity::Dark,palette:theme::base16_keys().into_iter().enumerate().map(|(n,key)|(key,format!("#{:06x}",n*1234))).collect(),fonts_sans:Some("Noto Sans".into()),fonts_mono:None}}
    #[test]fn yaml_is_normalized_and_round_trips(){let text=scheme_yaml(&scheme());assert!(text.starts_with("system: \"base16\""));assert_eq!(theme::parse_scheme(&text).unwrap(),scheme())}
    #[test]fn only_a_slug_reaches_a_file(){assert!(valid_id("a-good-theme"));for id in ["","A","../other","a/b","-bad","bad.yml"]{assert!(!valid_id(id))}}
    #[test]fn create_update_export_and_undo_use_the_same_files(){let dir=std::env::temp_dir().join(format!("awui-theme-library-{}",rand::random::<u64>()));let library=ThemeLibrary::new(Some(dir.clone()));let body=serde_json::json!({"name":"Test Theme","variant":"dark","palette":scheme().palette,"fonts":{"sans":"Noto Sans"}});let made=library.create(&body).unwrap();assert_eq!(made["id"],"test-theme");assert!(library.read("test-theme").unwrap().contains("palette:"));library.remove("test-theme").unwrap();assert!(library.create(&serde_json::json!({"yaml":scheme_yaml(&scheme()),"id":"test-theme"})).is_ok());assert_eq!(library.update("test-theme",&body).unwrap()["name"],"Test Theme");let _=std::fs::remove_dir_all(dir);}
    /// The reference's `themeSlug`: an accented name slugs to its base letters, and a name of only marks is "theme".
    #[test]fn a_slug_folds_accented_names_like_the_reference(){let taken=HashSet::new();assert_eq!(slug("Gruvbox Dark (Hard)",&taken),"gruvbox-dark-hard");assert_eq!(slug("日本",&taken),"theme");assert_eq!(slug("Émile",&taken),"e-mile");assert_eq!(slug("Cafééros",&taken),"cafe-e-ros");let clash=HashSet::from(["gruvbox-dark-hard","gruvbox-dark-hard-2"]);assert_eq!(slug("Gruvbox Dark (Hard)",&clash),"gruvbox-dark-hard-3")}
    /// A symlinked file (home-manager's) is listed and usable, but an update and a delete are refused there.
    #[cfg(unix)]#[test]fn a_symlinked_theme_is_read_only_and_never_changed(){let dir=std::env::temp_dir().join(format!("awui-theme-library-{}",rand::random::<u64>()));let outside=std::env::temp_dir().join(format!("awui-theme-library-store-{}.yml",rand::random::<u64>()));std::fs::create_dir_all(&dir).unwrap();let text=scheme_yaml(&scheme());std::fs::write(&outside,&text).unwrap();std::os::unix::fs::symlink(&outside,dir.join("linked.yml")).unwrap();let library=ThemeLibrary::new(Some(dir.clone()));let listed=library.list();assert_eq!(listed.len(),1);assert_eq!(listed[0]["id"],"linked");assert_eq!(listed[0]["readOnly"],true);let body=serde_json::json!({"name":"Changed","variant":"dark","palette":scheme().palette});assert_eq!(library.update("linked",&body).unwrap_err().code,"theme_read_only");assert_eq!(library.remove("linked").unwrap_err().code,"theme_read_only");assert_eq!(std::fs::read_to_string(&outside).unwrap(),text,"a refused write leaves the linked file byte-identical");let _=std::fs::remove_dir_all(dir);let _=std::fs::remove_file(outside);}
    /// A broken file is listed with its problem so its owner can remove it, and the removal answers no YAML.
    #[test]fn a_broken_file_is_listed_with_its_problem_and_still_removable(){let dir=std::env::temp_dir().join(format!("awui-theme-library-{}",rand::random::<u64>()));std::fs::create_dir_all(&dir).unwrap();std::fs::write(dir.join("broken.yml"),"palette:\n  base00: '000000'\n").unwrap();let library=ThemeLibrary::new(Some(dir.clone()));let listed=library.list();assert_eq!(listed.len(),1);assert_eq!(listed[0]["id"],"broken");assert!(listed[0]["problem"].as_str().unwrap().contains("missing base01"));assert_eq!(library.read("broken").unwrap_err().status,422);let removed=library.remove("broken").unwrap();assert_eq!(removed["yaml"],"");assert!(library.list().is_empty());let _=std::fs::remove_dir_all(dir);}
    /// The folder the library creates is the user's own settings: private (0o700) and its files 0o600.
    #[cfg(unix)]#[test]fn the_created_folder_and_files_are_private(){let dir=std::env::temp_dir().join(format!("awui-theme-library-{}",rand::random::<u64>()));let library=ThemeLibrary::new(Some(dir.clone()));use std::os::unix::fs::PermissionsExt;library.create(&serde_json::json!({"name":"My Theme","variant":"dark","palette":scheme().palette})).unwrap();assert_eq!(std::fs::metadata(&dir).unwrap().permissions().mode()&0o777,0o700);assert_eq!(std::fs::metadata(dir.join("my-theme.yml")).unwrap().permissions().mode()&0o777,0o600);let _=std::fs::remove_dir_all(dir);}
}
