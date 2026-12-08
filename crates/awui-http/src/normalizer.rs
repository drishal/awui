//! The normalizer's only real HTTP transport. The harness owns redaction, request
//! construction and the gate; this module owns ureq, rustls and the blocking thread.
//! Non-HTTPS URLs are valid only for the local Clef-flash backend. Every remote backend
//! must use TLS, and redirects never carry a provider key to another origin.

use std::time::Duration;

use awui_harness::normalizer::config::NormalizerBackend;
use awui_harness::normalizer::service::{MAX_REPLY_CHARS, NormalizerTransport, TransportError, TransportRequest, TransportResponse};

#[derive(Debug, Clone, Copy, Default)]
pub struct UreqTransport;

impl NormalizerTransport for UreqTransport {
    fn post<'a>(&'a self, request: TransportRequest) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<TransportResponse, TransportError>> + Send + 'a>> {
        Box::pin(async move {
            tokio::task::spawn_blocking(move || send(request)).await.unwrap_or(Err(TransportError::Other))
        })
    }
}

/// The HTTP call itself, on the blocking worker. HTTP is for the local backend only.
fn send(request: TransportRequest) -> Result<TransportResponse, TransportError> {
    if !secure_url(request.backend, &request.url) {
        return Err(TransportError::Other);
    }
    let timeout = Duration::from_millis(request.timeout_ms);
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .proxy(None)
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_global(Some(timeout))
        .timeout_connect(Some(timeout))
        .timeout_recv_response(Some(timeout))
        .timeout_recv_body(Some(timeout))
        .build()
        .into();
    let mut outgoing = agent.post(&request.url);
    for (name, value) in request.headers {
        outgoing = outgoing.header(&name, &value);
    }
    let mut response = outgoing.send(request.body).map_err(|error| if matches!(error, ureq::Error::Timeout(_)) { TransportError::Timeout } else { TransportError::Other })?;
    let status = response.status().as_u16();
    // The small extra byte lets service.rs distinguish too large from exactly 256 KiB.
    // Its bounded reader treats larger bodies as a transport error before allocating them.
    let body = response.body_mut().with_config().limit((MAX_REPLY_CHARS + 1) as u64).read_to_string().map_err(|error| if matches!(error, ureq::Error::BodyExceedsLimit(_)) { TransportError::TooLarge } else { TransportError::Other })?;
    Ok(TransportResponse { status, body })
}

/// Shared by the HTTP app when it plans its own backends. The URL guard is deliberately
/// separate from the harness's request table: config keys never enter this crate's state JSON.
pub fn secure_url(backend: NormalizerBackend, url: &str) -> bool {
    match backend {
        NormalizerBackend::LocalClefFlash => url.starts_with("http://") || url.starts_with("https://"),
        _ => url.starts_with("https://"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_local_backend_can_use_plain_http() {
        assert!(secure_url(NormalizerBackend::LocalClefFlash, "http://127.0.0.1:8000/v1/systemone"));
        assert!(secure_url(NormalizerBackend::LocalClefFlash, "https://local.test/v1/systemone"));
        assert!(!secure_url(NormalizerBackend::CommandCodeJev, "http://remote.test/v1/systemone"));
        assert!(!secure_url(NormalizerBackend::Jev, "http://remote.test/v1/systemone"));
        assert!(!secure_url(NormalizerBackend::WorkersAiClefFlash, "http://remote.test/v1/systemone"));
        assert!(secure_url(NormalizerBackend::CommandCodeJev, "https://remote.test/v1/systemone"));
    }
}
