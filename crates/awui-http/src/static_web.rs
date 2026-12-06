//! The web app as the server hands it out (`src/server/static-web.ts`): the shell
//! with the theme its first frame paints, the built folder's files with Vite's
//! caching rules, the compressed text assets, and the single-page fallback.
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use axum::body::Body;
use axum::http::{HeaderMap, HeaderValue, Method, Request, StatusCode, header};
use axum::response::{IntoResponse, Response};
use bytes::Bytes;

use awui_core::theme::boot_html;

use crate::app::{AppState, Trusted};
use crate::assets::{cache_control_for, content_type_for_path};
use crate::compress::{compressible, negotiate};

/// The shell answers these names; every other path is a file, or the app's own deep link.
fn is_shell_path(path: &str) -> bool {
    path == "/" || path == "/index.html" || path.starts_with("/page-guest/")
}

/// Serve one non-`/api` request: the shell, an asset, or the single-page fallback.
pub async fn static_response(state: &AppState, req: Request<Body>, trusted: &Trusted) -> Response {
    let method = req.method().clone();
    if method != Method::GET && method != Method::HEAD {
        return StatusCode::NOT_FOUND.into_response();
    }
    let raw_path = req.uri().path().to_string();
    let path = match percent_decode(&raw_path) {
        Some(path) => path,
        None => return StatusCode::BAD_REQUEST.into_response(),
    };
    if is_shell_path(&path) {
        return shell_response(state, trusted).await;
    }
    if state.web().disk_dir.is_some() {
        let headers = req.headers();
        if let Some(response) = compressed_static(state, headers, &method, &path).await {
            return response;
        }
        if let Some(response) = disk_static(state, headers, &method, &path).await {
            return response;
        }
        return shell_response(state, trusted).await;
    }
    // The binary carries the bundle: an unknown path gets the shell, never a 404.
    let served = if state.web().embedded_file(&path).is_some() {
        path.clone()
    } else {
        "/index.html".to_string()
    };
    let Some(file) = state.web().embedded_file(&served) else {
        return (StatusCode::NOT_FOUND, "").into_response();
    };
    let cache = cache_control_for(&served);
    let head_only = method == Method::HEAD;
    let body_bytes = Bytes::from_static(file.bytes);
    let accept = req
        .headers()
        .get(header::ACCEPT_ENCODING)
        .and_then(|v| v.to_str().ok());
    let encoding = if compressible(file.content_type, body_bytes.len()) {
        negotiate(accept)
    } else {
        None
    };
    let mut response = if let Some(encoding) = encoding {
        match state
            .compression()
            .get(&served, encoding, Arc::new(body_bytes.to_vec()), true)
            .await
        {
            Some(compressed) => {
                let mut response = (
                    StatusCode::OK,
                    body_or_empty(head_only, compressed.as_ref().clone()),
                )
                    .into_response();
                response.headers_mut().insert(
                    header::CONTENT_ENCODING,
                    HeaderValue::from_static(encoding.as_str()),
                );
                response
                    .headers_mut()
                    .insert(header::VARY, HeaderValue::from_static("Accept-Encoding"));
                response
            }
            None => (StatusCode::OK, body_or_empty(head_only, body_bytes.clone())).into_response(),
        }
    } else {
        (StatusCode::OK, body_or_empty(head_only, body_bytes.clone())).into_response()
    };
    let headers = response.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(file.content_type),
    );
    if !headers.contains_key(header::CONTENT_LENGTH) {
        headers.insert(
            header::CONTENT_LENGTH,
            HeaderValue::from_str(&body_bytes.len().to_string())
                .unwrap_or(HeaderValue::from_static("0")),
        );
    }
    response
        .headers_mut()
        .insert(header::VARY, HeaderValue::from_static("Accept-Encoding"));
    response
}

fn body_or_empty(head_only: bool, bytes: Bytes) -> Body {
    if head_only {
        Body::empty()
    } else {
        Body::from(bytes)
    }
}

/// The shell, with the theme a signed-in page boots with.
async fn shell_response(state: &AppState, trusted: &Trusted) -> Response {
    let Some(html) = state.web().shell_html().await else {
        return StatusCode::NOT_FOUND.into_response();
    };
    // A visitor who is not signed in is told no more than /api/theme tells them: no theme at all.
    let body = if state.signed_in(&trusted.trust, &trusted.headers) {
        boot_html(&html, &state.boot_theme())
    } else {
        html
    };
    let mut response = Response::new(Body::from(body));
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/html; charset=utf-8"),
    );
    response
}

/// A text asset as brotli or gzip, compressed once and kept; null when the file is
/// missing, is not text, or the client accepts no encoding (the static file path
/// then answers it unchanged).
async fn compressed_static(
    state: &AppState,
    headers: &HeaderMap,
    method: &Method,
    path: &str,
) -> Option<Response> {
    if path.ends_with('/') {
        return None;
    }
    let accept = headers
        .get(header::ACCEPT_ENCODING)
        .and_then(|v| v.to_str().ok());
    let encoding = negotiate(accept)?;
    let (file, meta) = state.web().disk_file(path).await?;
    let content_type = content_type_for_path(path);
    if !compressible(content_type, meta.len() as usize) {
        return None;
    }
    let body = tokio::fs::read(&file).await.ok()?;
    let version = format!("{}:{}", mtime_ms(&meta), meta.len());
    let out = state
        .compression()
        .get(&format!("{path}:{version}"), encoding, Arc::new(body), true)
        .await?;
    let head_only = *method == Method::HEAD;
    let mut response = (
        StatusCode::OK,
        body_or_empty(head_only, out.as_ref().clone()),
    )
        .into_response();
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_ENCODING,
        HeaderValue::from_static(encoding.as_str()),
    );
    headers.insert(header::VARY, HeaderValue::from_static("Accept-Encoding"));
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static(cache_control_for(path)),
    );
    headers.insert(
        header::CONTENT_LENGTH,
        HeaderValue::from_str(&out.len().to_string()).unwrap_or(HeaderValue::from_static("0")),
    );
    Some(response)
}

/// A file as express.static sends it: Cache-Control by path, Last-Modified and a
/// weak ETag, a conditional request answered 304, and one byte range at a time.
async fn disk_static(
    state: &AppState,
    headers: &HeaderMap,
    method: &Method,
    path: &str,
) -> Option<Response> {
    let decoded = path.to_string();
    let (file, meta) = match state.web().disk_file(&decoded).await {
        Some(found) => Some(found),
        None if decoded.ends_with('/') => {
            state
                .web()
                .disk_file(&format!("{}index.html", decoded.trim_end_matches('/')))
                .await
        }
        None => None,
    }?;
    let content_type = content_type_for_path(file.to_str().unwrap_or(&decoded));
    let body = tokio::fs::read(&file).await.ok()?;
    let len = body.len();
    let last_modified = http_date(meta.modified().unwrap_or(UNIX_EPOCH));
    let etag = format!("W/\"{:x}-{:x}\"", len, mtime_ms(&meta));
    let mut response_headers = HeaderMap::new();
    response_headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static(cache_control_for(&decoded)),
    );
    response_headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    response_headers.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    response_headers.insert(
        header::LAST_MODIFIED,
        HeaderValue::from_str(&last_modified).ok()?,
    );
    response_headers.insert(header::ETAG, HeaderValue::from_str(&etag).ok()?);

    if !fresh(headers, &etag, &last_modified) {
        let head_only = *method == Method::HEAD;
        let range = range_of(headers, len);
        let (status, bytes) = match range {
            Some(RangeResult::Satisfiable { start, end }) => {
                let slice = Bytes::copy_from_slice(&body[start..=end]);
                response_headers.insert(
                    header::CONTENT_RANGE,
                    HeaderValue::from_str(&format!("bytes {start}-{end}/{len}")).ok()?,
                );
                response_headers.insert(
                    header::CONTENT_LENGTH,
                    HeaderValue::from_str(&slice.len().to_string()).ok()?,
                );
                (
                    StatusCode::PARTIAL_CONTENT,
                    if head_only {
                        Body::empty()
                    } else {
                        Body::from(slice)
                    },
                )
            }
            Some(RangeResult::Unsatisfiable) => {
                response_headers.insert(
                    header::CONTENT_RANGE,
                    HeaderValue::from_str(&format!("bytes */{len}")).ok()?,
                );
                return Some((StatusCode::RANGE_NOT_SATISFIABLE, response_headers).into_response());
            }
            None => {
                response_headers.insert(
                    header::CONTENT_LENGTH,
                    HeaderValue::from_str(&len.to_string()).ok()?,
                );
                (
                    StatusCode::OK,
                    if head_only {
                        Body::empty()
                    } else {
                        Body::from(body)
                    },
                )
            }
        };
        let mut response = (status, bytes).into_response();
        for (name, value) in response_headers.iter() {
            response.headers_mut().insert(name.clone(), value.clone());
        }
        return Some(response);
    }

    response_headers.remove(header::CONTENT_TYPE);
    response_headers.remove(header::CONTENT_LENGTH);
    // A conditional GET keeps the validators and the cache rule, and sends nothing.
    response_headers.insert(header::CONTENT_LENGTH, HeaderValue::from_static("0"));
    Some((StatusCode::NOT_MODIFIED, response_headers).into_response())
}

enum RangeResult {
    Satisfiable { start: usize, end: usize },
    Unsatisfiable,
}

/// One `bytes=start-end` range; null when the request asks for none or for several.
fn range_of(headers: &HeaderMap, len: usize) -> Option<RangeResult> {
    let value = headers.get(header::RANGE)?.to_str().ok()?;
    let spec = value.strip_prefix("bytes=")?.trim();
    if spec.contains(',') {
        return None;
    }
    let (from, to) = spec.split_once('-')?;
    if from.is_empty() {
        let suffix: usize = to.trim().parse().ok()?;
        if suffix == 0 || len == 0 {
            return Some(RangeResult::Unsatisfiable);
        }
        let start = len.saturating_sub(suffix);
        return Some(RangeResult::Satisfiable {
            start,
            end: len - 1,
        });
    }
    let start: usize = from.trim().parse().ok()?;
    if start >= len {
        return Some(RangeResult::Unsatisfiable);
    }
    let end = if to.trim().is_empty() {
        len - 1
    } else {
        to.trim().parse::<usize>().ok()?.min(len - 1)
    };
    if end < start {
        return Some(RangeResult::Unsatisfiable);
    }
    Some(RangeResult::Satisfiable { start, end })
}

/// Whether a conditional GET matches what this server would send.
fn fresh(headers: &HeaderMap, etag: &str, last_modified: &str) -> bool {
    if let Some(if_none_match) = headers
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
    {
        return if_none_match
            .split(',')
            .map(str::trim)
            .any(|tag| tag == etag || tag == "*");
    }
    if let Some(since) = headers
        .get(header::IF_MODIFIED_SINCE)
        .and_then(|v| v.to_str().ok())
        && let Some(modified) = parse_http_date(last_modified)
        && let Some(since) = parse_http_date(since)
    {
        return since >= modified;
    }
    false
}

fn mtime_ms(meta: &std::fs::Metadata) -> i64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// A date as `Sun, 06 Nov 1994 08:49:37 GMT`.
pub fn http_date(at: SystemTime) -> String {
    let secs = at
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0) as i64;
    let days = secs.div_euclid(86_400);
    let time = secs.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    let weekday = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"][(days.rem_euclid(7)) as usize];
    let names = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    format!(
        "{weekday}, {day:02} {} {year:04} {:02}:{:02}:{:02} GMT",
        names[(month - 1) as usize],
        time / 3600,
        (time % 3600) / 60,
        time % 60
    )
}

/// Days since 1970-01-01 as a civil date (Howard Hinnant's algorithm).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// Parse the one date form browsers send back (`Sun, 06 Nov 1994 08:49:37 GMT`).
fn parse_http_date(text: &str) -> Option<SystemTime> {
    let mut parts = text.split_whitespace();
    let _weekday = parts.next()?;
    let day: u32 = parts.next()?.parse().ok()?;
    let month = match parts.next()? {
        "Jan" => 1,
        "Feb" => 2,
        "Mar" => 3,
        "Apr" => 4,
        "May" => 5,
        "Jun" => 6,
        "Jul" => 7,
        "Aug" => 8,
        "Sep" => 9,
        "Oct" => 10,
        "Nov" => 11,
        "Dec" => 12,
        _ => return None,
    };
    let year: i64 = parts.next()?.parse().ok()?;
    let mut clock = parts.next()?.split(':');
    let hour: i64 = clock.next()?.parse().ok()?;
    let minute: i64 = clock.next()?.parse().ok()?;
    let second: i64 = clock.next()?.parse().ok()?;
    let days = days_from_civil(year, month, day);
    let secs = days * 86_400 + hour * 3600 + minute * 60 + second;
    Some(UNIX_EPOCH + Duration::from_secs(secs.max(0) as u64))
}

fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let mp = if month > 2 { month - 3 } else { month + 9 } as u64;
    let doy = (153 * mp + 2) / 5 + day as u64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe as i64 - 719_468
}

/// Percent-decode a URL path; None on a malformed escape.
fn percent_decode(path: &str) -> Option<String> {
    if !path.contains('%') {
        return Some(path.to_string());
    }
    let bytes = path.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = path.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_round_trip() {
        let at = UNIX_EPOCH + Duration::from_secs(784_111_777);
        assert_eq!(http_date(at), "Sun, 06 Nov 1994 08:49:37 GMT");
        let parsed = parse_http_date("Sun, 06 Nov 1994 08:49:37 GMT").unwrap();
        assert_eq!(parsed, at);
    }

    #[test]
    fn ranges_are_one_at_a_time() {
        let mut headers = HeaderMap::new();
        headers.insert(header::RANGE, "bytes=0-3".parse().unwrap());
        match range_of(&headers, 10) {
            Some(RangeResult::Satisfiable { start: 0, end: 3 }) => {}
            _ => panic!("expected 0-3"),
        }
        headers.insert(header::RANGE, "bytes=-2".parse().unwrap());
        match range_of(&headers, 10) {
            Some(RangeResult::Satisfiable { start: 8, end: 9 }) => {}
            _ => panic!("expected the last two bytes"),
        }
        headers.insert(header::RANGE, "bytes=20-".parse().unwrap());
        assert!(matches!(
            range_of(&headers, 10),
            Some(RangeResult::Unsatisfiable)
        ));
        headers.insert(header::RANGE, "bytes=0-1,4-5".parse().unwrap());
        assert!(range_of(&headers, 10).is_none());
    }
}
