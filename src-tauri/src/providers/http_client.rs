use std::sync::Arc;
use std::time::Duration;

use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use serde_json::Value;

use crate::services::network_blocker::NetworkBlockerService;

const MAX_RESPONSE_BYTES: usize = 8 * 1024 * 1024;

#[derive(Debug, Clone)]
pub enum HttpErrorKind {
    Blocked,
    ConnectTimeout,
    Timeout,
    Status(u16),
    Network(String),
    Parse(String),
}

#[derive(Debug, Clone)]
pub struct HttpError {
    pub kind: HttpErrorKind,
    pub message: String,
    /// True when no HTTP response byte was ever received: TCP connect, DNS resolution,
    /// TLS handshake, or connect timeout. Callers must not cascade to secondary endpoints.
    pub unreachable: bool,
}

impl HttpError {
    pub fn is_connect_or_dns_failure(&self) -> bool {
        self.unreachable
    }

    /// True when the exchange did not complete (connect, DNS, TLS, timeout, broken stream or
    /// blocked host), so no secondary endpoint may be tried.
    pub fn is_transport_failure(&self) -> bool {
        self.unreachable
            || matches!(
                self.kind,
                HttpErrorKind::ConnectTimeout
                    | HttpErrorKind::Timeout
                    | HttpErrorKind::Network(_)
                    | HttpErrorKind::Blocked
            )
    }

    pub fn status(status: u16) -> Self {
        Self {
            kind: HttpErrorKind::Status(status),
            message: format!("HTTP error status {status}"),
            unreachable: false,
        }
    }
}

impl std::fmt::Display for HttpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for HttpError {}

fn classify_send_error(err: &reqwest::Error, timeout_ms: u64) -> HttpError {
    let connect_phase = err.is_connect();
    let timed_out = err.is_timeout();
    let (kind, message) = if connect_phase && timed_out {
        (
            HttpErrorKind::ConnectTimeout,
            format!("Connection timed out after {timeout_ms}ms."),
        )
    } else if timed_out {
        (
            HttpErrorKind::Timeout,
            format!("Request timed out after {timeout_ms}ms."),
        )
    } else {
        (
            HttpErrorKind::Network("Request failed".into()),
            "Network error: request failed.".into(),
        )
    };
    HttpError {
        kind,
        message,
        unreachable: connect_phase,
    }
}

fn body_read_error(err: &reqwest::Error) -> HttpError {
    let kind = if err.is_timeout() {
        HttpErrorKind::Timeout
    } else {
        HttpErrorKind::Network("Response body read failed".into())
    };
    HttpError {
        kind,
        message: "Failed reading response body.".into(),
        unreachable: false,
    }
}

fn blocked_error(reason: String) -> HttpError {
    HttpError {
        kind: HttpErrorKind::Blocked,
        message: reason,
        unreachable: false,
    }
}

pub struct HttpResponseData {
    pub status: u16,
    pub body: Vec<u8>,
    pub retry_after_sec: Option<u64>,
}

async fn read_response(mut response: reqwest::Response) -> Result<HttpResponseData, HttpError> {
    let status = response.status().as_u16();
    let retry_after_sec = parse_retry_after(response.headers());
    let mut body = Vec::new();
    let too_large = || HttpError {
        kind: HttpErrorKind::Network("Response too large".into()),
        message: "Provider response exceeded the 8 MiB limit.".into(),
        unreachable: false,
    };
    if response
        .content_length()
        .is_some_and(|length| length > MAX_RESPONSE_BYTES as u64)
    {
        return Err(too_large());
    }
    // Reqwest decodes HTTP compression before yielding these chunks.
    while let Some(chunk) = response.chunk().await.map_err(|e| body_read_error(&e))? {
        if chunk.len() > MAX_RESPONSE_BYTES - body.len() {
            return Err(too_large());
        }
        body.extend_from_slice(&chunk);
    }
    Ok(HttpResponseData {
        status,
        body,
        retry_after_sec,
    })
}

fn parse_retry_after(headers: &reqwest::header::HeaderMap) -> Option<u64> {
    headers
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<u64>().ok())
}

impl HttpResponseData {
    /// Turns a non-2xx response into a typed status error.
    pub fn ensure_success(self) -> Result<Self, HttpError> {
        if (200..300).contains(&self.status) {
            Ok(self)
        } else {
            Err(HttpError::status(self.status))
        }
    }

    pub fn text_utf8(&self) -> String {
        String::from_utf8_lossy(&self.body).to_string()
    }

    pub fn json_value(&self) -> Result<Value, HttpError> {
        serde_json::from_slice(&self.body).map_err(|e| HttpError {
            kind: HttpErrorKind::Parse("Invalid JSON response".into()),
            message: format!(
                "Invalid JSON response at line {}, column {}.",
                e.line(),
                e.column()
            ),
            unreachable: false,
        })
    }
}

pub struct ProviderHttpClient {
    client: reqwest::Client,
    blocker: Arc<NetworkBlockerService>,
}

impl ProviderHttpClient {
    pub fn new(blocker: Arc<NetworkBlockerService>) -> Self {
        let redirect_blocker = blocker.clone();
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(3))
            .timeout(Duration::from_secs(12))
            .referer(false)
            .redirect(reqwest::redirect::Policy::custom(move |attempt| {
                // Custom credentials (including X-API-Key) must stay on the original origin.
                if attempt
                    .previous()
                    .first()
                    .is_some_and(|url| url.origin() != attempt.url().origin())
                {
                    return attempt.stop();
                }
                if redirect_blocker.check_url(attempt.url().as_str()).is_err() {
                    return attempt.stop();
                }
                reqwest::redirect::Policy::default().redirect(attempt)
            }))
            .build()
            .expect("Provider HTTP client configuration must be valid");
        Self { client, blocker }
    }

    fn build_headers(extra: &[(&str, &str)]) -> HeaderMap {
        let mut map = HeaderMap::new();
        for (k, v) in extra {
            if let (Ok(name), Ok(val)) = (
                HeaderName::from_bytes(k.as_bytes()),
                HeaderValue::from_str(v),
            ) {
                let mut val = val;
                if matches!(name.as_str(), "authorization" | "cookie" | "x-api-key") {
                    val.set_sensitive(true);
                }
                map.insert(name, val);
            }
        }
        map
    }

    pub async fn get_bytes(
        &self,
        url: &str,
        headers: &[(&str, &str)],
        timeout_ms: u64,
    ) -> Result<HttpResponseData, HttpError> {
        if let Err(reason) = self.blocker.check_url(url) {
            return Err(blocked_error(reason));
        }
        let resp = self
            .client
            .get(url)
            .headers(Self::build_headers(headers))
            .timeout(Duration::from_millis(timeout_ms))
            .send()
            .await
            .map_err(|e| classify_send_error(&e, timeout_ms))?;

        read_response(resp).await
    }

    pub async fn post_form(
        &self,
        url: &str,
        form_body: &str,
        headers: &[(&str, &str)],
        timeout_ms: u64,
    ) -> Result<HttpResponseData, HttpError> {
        if let Err(reason) = self.blocker.check_url(url) {
            return Err(blocked_error(reason));
        }
        let mut h = Self::build_headers(headers);
        h.insert(
            reqwest::header::CONTENT_TYPE,
            HeaderValue::from_static("application/x-www-form-urlencoded"),
        );
        let resp = self
            .client
            .post(url)
            .headers(h)
            .body(form_body.to_string())
            .timeout(Duration::from_millis(timeout_ms))
            .send()
            .await
            .map_err(|e| classify_send_error(&e, timeout_ms))?;

        read_response(resp).await
    }

    pub async fn post_json_checked(
        &self,
        url: &str,
        json_body: &Value,
        headers: &[(&str, &str)],
        timeout_ms: u64,
    ) -> Result<Value, HttpError> {
        if let Err(reason) = self.blocker.check_url(url) {
            return Err(blocked_error(reason));
        }
        let resp = self
            .client
            .post(url)
            .headers(Self::build_headers(headers))
            .json(json_body)
            .timeout(Duration::from_millis(timeout_ms))
            .send()
            .await
            .map_err(|e| classify_send_error(&e, timeout_ms))?;

        read_response(resp).await?.ensure_success()?.json_value()
    }
}
