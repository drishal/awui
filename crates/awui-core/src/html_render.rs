//! Immutable agent-published documents, addressed by render id rather than a path.
//! The HTTP crate supplies CSP/ownership; this module owns the 512 KiB private store.
use std::path::{Path, PathBuf};
use sha2::{Digest,Sha256};

pub const MAX_BYTES:usize=512*1024;
pub fn is_render_id(id:&str)->bool{ id.len()==32&&id.bytes().all(|byte|byte.is_ascii_digit()||(b'a'..=b'f').contains(&byte)) }
fn file(state_dir:&Path,id:&str)->Option<PathBuf>{is_render_id(id).then(||state_dir.join("html-render").join(format!("{id}.html")))}
pub fn save(state_dir:&Path,html:&str,title:&str,height:f64)->Result<serde_json::Value,String>{
    if html.trim().is_empty(){return Err("The document is empty".into());}
    if html.len()>MAX_BYTES||!height.is_finite(){return Err("The document or its dimensions exceed the page limit".into());}
    let mut digest=Sha256::new();digest.update(html.as_bytes());digest.update(rand::random::<[u8;8]>());let digest=digest.finalize();
    let id=digest.iter().take(16).map(|byte|format!("{byte:02x}")).collect::<String>();
    let path=file(state_dir,&id).ok_or_else(||"Invalid render id".to_string())?;
    let folder=path.parent().ok_or_else(||"The render store has no parent".to_string())?;std::fs::create_dir_all(folder).map_err(|error|error.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::{OpenOptionsExt,PermissionsExt};
        std::fs::set_permissions(folder,std::fs::Permissions::from_mode(0o700)).map_err(|error|error.to_string())?;
        let mut options=std::fs::OpenOptions::new();options.write(true).create(true).truncate(true).mode(0o600);
        std::io::Write::write_all(&mut options.open(&path).map_err(|error|error.to_string())?,html.as_bytes()).map_err(|error|error.to_string())?;
    }
    #[cfg(not(unix))]
    std::fs::write(&path,html).map_err(|error|error.to_string())?;
    Ok(serde_json::json!({"id":id,"title":title.chars().take(200).collect::<String>(),"height":height.round().clamp(80.0,2000.0) as i64}))
}
pub fn read(state_dir:&Path,id:&str)->Option<String>{std::fs::read_to_string(file(state_dir,id)?).ok().filter(|html|html.len()<=MAX_BYTES)}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn ids_cannot_escape_and_documents_round_trip_privately(){
        let root=std::env::temp_dir().join(format!("awui-html-render-{}",rand::random::<u64>()));
        assert!(!is_render_id("../00000000000000000000000000000000"));
        let reference=save(&root,"<html>report</html>","Report",300.0).unwrap();
        assert_eq!(read(&root,reference["id"].as_str().unwrap()).unwrap(),"<html>report</html>");
        assert!(save(&root,"","x",300.0).is_err());let _=std::fs::remove_dir_all(root);
    }
}
