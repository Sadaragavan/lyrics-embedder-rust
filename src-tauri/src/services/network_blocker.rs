use std::collections::HashSet;
use std::sync::Mutex;

use url::Url;

use crate::types::BlockedNetworkRequest;

pub struct NetworkBlockerService {
    enabled: bool,
    allowed_origins: HashSet<String>,
    blocked: Mutex<Vec<BlockedNetworkRequest>>,
}

impl NetworkBlockerService {
    pub fn from_env() -> Self {
        let enabled = std::env::var("LRC_EMBEDDER_E2E_BLOCK_NETWORK")
            .map(|v| v.trim() == "1")
            .unwrap_or(false);

        let mut allowed = HashSet::new();
        for (k, v) in std::env::vars() {
            if k.starts_with("LRC_EMBEDDER_TEST_") {
                if let Ok(parsed) = Url::parse(v.trim()) {
                    allowed.insert(parsed.origin().ascii_serialization());
                }
            }
        }
        Self {
            enabled,
            allowed_origins: allowed,
            blocked: Mutex::new(Vec::new()),
        }
    }

    pub fn is_blocking_enabled(&self) -> bool {
        self.enabled
    }

    pub fn check_url(&self, raw_url: &str) -> Result<(), String> {
        if !self.enabled {
            return Ok(());
        }
        let Ok(parsed) = Url::parse(raw_url) else {
            return Ok(());
        };
        let scheme = parsed.scheme();
        if matches!(scheme, "file" | "media" | "data" | "blob" | "ipc") {
            return Ok(());
        }
        let origin = parsed.origin().ascii_serialization();
        if self.allowed_origins.contains(&origin) {
            return Ok(());
        }
        let ts = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        if let Ok(mut guard) = self.blocked.lock() {
            guard.push(BlockedNetworkRequest {
                url: raw_url.to_string(),
                timestamp: ts,
            });
        }
        Err(format!("Blocked outbound network request in offline mode: {origin}"))
    }

    pub fn get_blocked_requests(&self) -> Vec<BlockedNetworkRequest> {
        self.blocked
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }
}
