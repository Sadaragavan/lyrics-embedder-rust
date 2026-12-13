use std::sync::Arc;
use std::time::Duration;

use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use serde_json::Value;

use crate::services::network_blocker::NetworkBlockerService;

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
            HttpErrorKind::Network(format!("{err}")),
            format!("Network error: {err}"),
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
        HttpErrorKind::Network(format!("{err}"))
    };
    HttpError {
        kind,
        message: format!("Failed reading response body: {err}"),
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
            kind: HttpErrorKind::Parse(format!("{e}")),
            message: format!("Invalid JSON response: {e}"),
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
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(3))
            .timeout(Duration::from_secs(12))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self { client, blocker }
    }

    fn build_headers(extra: &[(&str, &str)]) -> HeaderMap {
        let mut map = HeaderMap::new();
        for (k, v) in extra {
            if let (Ok(name), Ok(val)) = (
                HeaderName::from_bytes(k.as_bytes()),
                HeaderValue::from_str(v),
            ) {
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

        let status = resp.status().as_u16();
        let retry_after_sec = parse_retry_after(resp.headers());
        let bytes = resp.bytes().await.map_err(|e| body_read_error(&e))?;
        Ok(HttpResponseData {
            status,
            body: bytes.to_vec(),
            retry_after_sec,
        })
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

        let status = resp.status().as_u16();
        let retry_after_sec = parse_retry_after(resp.headers());
        let bytes = resp.bytes().await.map_err(|e| body_read_error(&e))?;
        Ok(HttpResponseData {
            status,
            body: bytes.to_vec(),
            retry_after_sec,
        })
    }

    pub async fn post_json(
        &self,
        url: &str,
        json_body: &Value,
        headers: &[(&str, &str)],
        timeout_ms: u64,
    ) -> anyhow::Result<Value> {
        if let Err(reason) = self.blocker.check_url(url) {
            anyhow::bail!("{reason}");
        }
        let resp = self
            .client
            .post(url)
            .headers(Self::build_headers(headers))
            .json(json_body)
            .timeout(Duration::from_millis(timeout_ms))
            .send()
            .await?;

        let status = resp.status();
        let bytes = resp.bytes().await?;
        if !status.is_success() {
            anyhow::bail!("HTTP error status {}", status.as_u16());
        }
        Ok(serde_json::from_slice(&bytes)?)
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

        let status = resp.status().as_u16();
        let bytes = resp.bytes().await.map_err(|e| body_read_error(&e))?;
        if !(200..300).contains(&status) {
            return Err(HttpError::status(status));
        }
        serde_json::from_slice(&bytes).map_err(|e| HttpError {
            kind: HttpErrorKind::Parse(format!("{e}")),
            message: format!("Invalid JSON response: {e}"),
            unreachable: false,
        })
    }
}
