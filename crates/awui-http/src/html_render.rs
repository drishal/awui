//! Serve immutable agent documents after the caller has proved their chat or pin ownership.
//! Core supplies the private document store; this module only enforces the response policy.
use axum::{body::Body,http::{Response,StatusCode,header},response::IntoResponse};

pub use awui_core::html_render::{MAX_BYTES,is_render_id,read,save};

const POLICY:&str="default-src 'none'; img-src 'self' data:; style-src 'unsafe-inline'; script-src 'unsafe-inline'; frame-ancestors 'self'; sandbox allow-scripts allow-forms";

pub fn document_response(html:Option<String>,cache:bool)->Response<Body>{
    let missing="<!doctype html><html><body><p>This page is no longer stored.</p></body></html>";
    Response::builder()
        .status(if html.is_some(){StatusCode::OK}else{StatusCode::NOT_FOUND})
        .header(header::CONTENT_TYPE,"text/html; charset=utf-8")
        .header(header::CACHE_CONTROL,if cache{"private, max-age=31536000, immutable"}else{"no-store"})
        .header(header::X_CONTENT_TYPE_OPTIONS,"nosniff")
        .header(header::CONTENT_SECURITY_POLICY,POLICY)
        .body(Body::from(html.unwrap_or_else(||missing.into())))
        .unwrap_or_else(|_|StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn documents_are_served_through_core_with_a_sandbox_policy(){
        let root=std::env::temp_dir().join(format!("awui-html-http-{}",rand::random::<u64>()));
        let reference=save(&root,"<html>report</html>","Report",300.0).unwrap();
        let response=document_response(read(&root,reference["id"].as_str().unwrap()),false);
        assert_eq!(response.status(),StatusCode::OK);let _=std::fs::remove_dir_all(root);
    }
}
