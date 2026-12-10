//! Team page pins: bounded references to immutable render documents, never transcripts.
use std::{collections::BTreeMap, path::PathBuf, sync::Mutex};
use serde::{Deserialize, Serialize};

pub const MAX_PINS: usize = 12;
pub const MAX_VERSIONS: usize = 20;
pub const MAX_HEIGHT: f64 = 2000.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Hash)]
#[serde(rename_all = "lowercase")]
pub enum OwnerKind { Bot, Room }
impl OwnerKind { pub fn of(value:&str)->Option<Self>{match value{"bot"=>Some(Self::Bot),"room"=>Some(Self::Room),_=>None}} }

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Hash)]
pub struct Owner { pub kind: OwnerKind, pub id: String }
impl Owner {
    pub fn of(kind:&str,id:&str)->Option<Self>{
        let owner=Self{kind:OwnerKind::of(kind)?,id:id.to_string()};
        (!owner.id.is_empty() && owner.id.len()<=64 && owner.id.chars().all(|c|c.is_ascii_alphanumeric()||matches!(c,'-'|'_'|':'))).then_some(owner)
    }
    pub fn label(&self)->&'static str{match self.kind{OwnerKind::Bot=>"bot",OwnerKind::Room=>"room"}}
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Version {
    pub id:String, pub title:String, pub height:f64,
    #[serde(skip_serializing_if="Option::is_none")]
    pub heights:Option<Vec<(f64,f64)>>,
    #[serde(default)] pub source:String, #[serde(default)] pub at:i64,
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PageTarget {
    pub owner:Owner,
    #[serde(rename="renderId")] pub render_id:String,
    pub title:String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Page {
    pub owner:Owner, #[serde(rename="renderId")] pub render_id:String,
    pub title:String, pub versions:Vec<Version>,
    #[serde(rename="createdAt")] pub created_at:i64,
    #[serde(rename="updatedAt")] pub updated_at:i64,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageError { pub status:u16, pub code:&'static str, pub message:String }
fn err(status:u16,code:&'static str,message:impl Into<String>)->PageError{PageError{status,code,message:message.into()}}

#[derive(Debug)]
pub struct PinnedPages { file:Option<PathBuf>, pages:Mutex<BTreeMap<String,Page>> }
fn key(owner:&Owner,render:&str)->String{format!("{}:{}:{render}",owner.label(),owner.id)}
fn now()->i64{std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0,|duration|duration.as_millis()as i64)}
fn valid_version_metadata(value:&serde_json::Value)->bool{
    value["title"].as_str().is_some_and(|title|title.len()<=200)
        &&value["height"].as_f64().is_some_and(|height|height>=80.0&&height<=MAX_HEIGHT)
}
fn valid_ref(value:&serde_json::Value)->bool {
    crate::html_render::is_render_id(value["id"].as_str().unwrap_or(""))&&valid_version_metadata(value)
        && value["source"].as_str().is_none_or(|source|matches!(source,"chat"|"routine"|"room"))
        && value["at"].as_i64().is_none_or(|at|at>=0)
        && value["heights"].as_array().is_none_or(|rows|rows.len()<=32&&rows.iter().all(|pair|pair.as_array().is_some_and(|pair|pair.len()==2&&pair.iter().all(|value|value.as_f64().is_some_and(|n|n>0.0&&n<=100_000.0))&&pair[1].as_f64().unwrap_or(0.0)<=MAX_HEIGHT)))
}
fn valid_page(page:&Page)->bool {
    !page.render_id.is_empty() && crate::html_render::is_render_id(&page.render_id)
        && Owner::of(page.owner.label(),&page.owner.id).as_ref()==Some(&page.owner)
        && page.title.len()<=200 && page.created_at>=0 && page.updated_at>=0
        && !page.versions.is_empty() && page.versions.len()<=MAX_VERSIONS
        && page.versions.iter().all(|version|valid_ref(&serde_json::to_value(version).unwrap_or_default()))
}

impl PinnedPages {
    pub fn open(file:Option<PathBuf>)->Self {
        let mut rows:BTreeMap<String,Page>=BTreeMap::new();
        if let Some(file)=&file
            && std::fs::metadata(file).is_ok_and(|meta|meta.len()<=1024*1024)
            && let Ok(text)=std::fs::read_to_string(file)
            && let Ok(value)=serde_json::from_str::<serde_json::Value>(&text)
            && let Some(input)=value["pages"].as_array()
        {
            for row in input {
                let Ok(page)=serde_json::from_value::<Page>(row.clone())else{continue;};
                if valid_page(&page)&&rows.values().filter(|held|held.owner==page.owner).count()<MAX_PINS {rows.insert(key(&page.owner,&page.render_id),page);}
            }
        }
        Self{file,pages:Mutex::new(rows)}
    }
    pub fn list(&self,owner:&Owner,render:&str)->Result<Page,PageError>{
        self.pages.lock().map_err(|_|err(500,"internal","The page store is unavailable"))?.get(&key(owner,render)).cloned().ok_or_else(||err(404,"page_not_pinned","That page is not pinned here"))
    }
    pub fn for_owner(&self,owner:&Owner)->Vec<Page>{
        let mut pages=self.pages.lock().map(|rows|rows.values().filter(|page|page.owner==*owner).cloned().collect::<Vec<_>>()).unwrap_or_default();
        pages.sort_by(|a,b|b.updated_at.cmp(&a.updated_at));pages.truncate(MAX_PINS);pages
    }
    pub async fn pin(&self,owner:&Owner,reference:serde_json::Value)->Result<Page,PageError>{
        if !valid_ref(&reference){return Err(err(400,"invalid_request","A pinned render has bounded identity and dimensions"));}
        let version:Version=serde_json::from_value(reference).map_err(|_|err(400,"invalid_request","That render cannot be pinned"))?;
        let page={
            let version=Version{source:"chat".into(),at:now(),..version};
            let mut pages=self.pages.lock().map_err(|_|err(500,"internal","The page store is unavailable"))?;
            if let Some(existing)=pages.get(&key(owner,&version.id)){return Ok(existing.clone());}
            if pages.values().any(|page|page.owner==*owner&&page.title==version.title){return Err(err(409,"page_title_pinned","A page with that title is already pinned here; use another title"));}
            if pages.values().filter(|page|page.owner==*owner).count()>=MAX_PINS{return Err(err(409,"page_pin_limit",format!("Unpin an older page first. At most {MAX_PINS} pages belong to one {}",owner.label())));}
            let page=Page{owner:owner.clone(),render_id:version.id.clone(),title:version.title.clone(),versions:vec![version],created_at:now(),updated_at:now()};
            let key=key(owner,&page.render_id);
            pages.insert(key,page.clone());page
        };
        self.save().await?;Ok(page)
    }
    pub async fn add(&self,owner:&Owner,reference:serde_json::Value,source:&str,at:i64,earlier:bool)->Result<Option<Page>,PageError>{
        if !valid_ref(&reference) || !matches!(source,"chat"|"routine"|"room"){return Err(err(400,"invalid_request","That render cannot become a version"));}
        let mut version:Version=serde_json::from_value(reference).map_err(|_|err(400,"invalid_request","That render cannot become a version"))?;version.source=source.into();version.at=at;
        let page={
            let mut pages=self.pages.lock().map_err(|_|err(500,"internal","The page store is unavailable"))?;
            let Some(found)=pages.iter().find(|(_,page)|page.owner==*owner&&page.title==version.title&&(earlier||at>page.created_at)).map(|(key,_)|key.clone())else{return Ok(None);};
            let page=pages.get_mut(&found).expect("found page");
            if page.versions.iter().any(|entry|entry.id==version.id.as_str()){return Ok(Some(page.clone()));}
            page.versions.push(version);let excess=page.versions.len().saturating_sub(MAX_VERSIONS);page.versions.drain(..excess);page.updated_at=now();
            page.clone()
        };
        self.save().await?;Ok(Some(page))
    }
    pub async fn unpin(&self,owner:&Owner,render:&str)->Result<bool,PageError>{
        let removed=self.pages.lock().map_err(|_|err(500,"internal","The page store is unavailable"))?.remove(&key(owner,render)).is_some();
        if !removed{return Ok(false);}
        self.save().await?;Ok(true)
    }
    async fn save(&self)->Result<(),PageError>{
        let Some(file)=self.file.clone()else{return Ok(());};
        let rows=self.pages.lock().map_err(|_|err(500,"internal","The page store is unavailable"))?.values().cloned().collect::<Vec<_>>();
        awui_core::state::write_json(&file,&serde_json::json!({"pages":rows})).await.map_err(|error|err(500,"page_write",error.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pins_are_unique_capped_versioned_and_reversible(){
        let runtime=tokio::runtime::Runtime::new().unwrap();
        let owner=Owner::of("room","r1").unwrap();
        let store=PinnedPages::open(None);
        for at in 0..MAX_PINS {
            let title=format!("Page {at}");
            runtime.block_on(store.pin(&owner,serde_json::json!({"id":format!("{at:032x}"),"title":title,"height":80,"source":"chat","at":at as i64}))).unwrap();
        }
        let error=runtime.block_on(store.pin(&owner,serde_json::json!({"id":format!("{:032x}",MAX_PINS),"title":"Overflow","height":300}))).unwrap_err();
        assert_eq!(error.code,"page_pin_limit");
        assert!(tokio::runtime::Runtime::new().unwrap().block_on(store.unpin(&owner,&format!("{0:032x}",0))).unwrap());
        assert_eq!(store.for_owner(&owner).len(),MAX_PINS-1);
    }
    #[test]
    fn versions_are_deduplicated_and_newest_twenty_survive(){
        let runtime=tokio::runtime::Runtime::new().unwrap();
        let owner=Owner::of("room","r1").unwrap();let store=PinnedPages::open(None);
        runtime.block_on(store.pin(&owner,serde_json::json!({"id":format!("{0:032x}",0),"title":"Report","height":80}))).unwrap();
        let duplicate=runtime.block_on(store.add(&owner,serde_json::json!({"id":format!("{0:032x}",0),"title":"Report","height":80}),"room",now()+1,false)).unwrap();assert!(duplicate.is_some());
        let created=store.list(&owner,&format!("{0:032x}",0)).unwrap().created_at;
        for at in 1..=MAX_VERSIONS+2 {
            runtime.block_on(store.add(&owner,serde_json::json!({"id":format!("{at:032x}"),"title":"Report","height":80}),"room",created+at as i64,false)).unwrap().unwrap();
        }
        let page=store.list(&owner,&format!("{0:032x}",0)).unwrap();assert_eq!(page.versions.len(),MAX_VERSIONS,"versions: {}",page.versions.iter().map(|version|version.id.to_string()).collect::<Vec<_>>().join(","));
        let first=usize::from_str_radix(&page.versions.first().unwrap().id,16).unwrap();let last=usize::from_str_radix(&page.versions.last().unwrap().id,16).unwrap();assert_eq!(last-first,MAX_VERSIONS-1);
        assert!(runtime.block_on(store.add(&owner,serde_json::json!({"id":format!("{0:032x}",1),"title":"Unrelated","height":80}),"room",99,false)).unwrap().is_none());
    }
    #[test]
    fn valid_pages_survive_a_reload(){
        let runtime=tokio::runtime::Runtime::new().unwrap();
        let dir=std::env::temp_dir().join(format!("awui-page-store-{}",rand::random::<u64>()));
        let owner=Owner::of("bot","b1").unwrap();
        let store=PinnedPages::open(Some(dir.join("pinned-pages.json")));
        runtime.block_on(store.pin(&owner,serde_json::json!({"id":"0123456789abcdef0123456789abcdef","title":"Report","height":100}))).unwrap();
        assert_eq!(PinnedPages::open(Some(dir.join("pinned-pages.json"))).for_owner(&owner),store.for_owner(&owner));let _=std::fs::remove_dir_all(dir);
    }
}
