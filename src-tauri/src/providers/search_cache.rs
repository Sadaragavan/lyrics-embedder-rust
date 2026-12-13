use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::persistence::atomic_fs::{atomic_write_json, read_json_or_default};
use crate::types::{ProviderId, ProviderSearchCandidate, ProviderSearchQuery};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CacheEntry {
    pub provider: ProviderId,
    pub candidates: Vec<ProviderSearchCandidate>,
    pub instrumental_detected: bool,
    pub cached_at_ms: i64,
}

const CACHE_TTL_MS: i64 = 1000 * 60 * 60 * 12;

pub fn build_search_cache_key(
    provider: ProviderId,
    query: &ProviderSearchQuery,
    duration_tolerance_sec: f64,
    has_secret: bool,
) -> String {
    serde_json::json!([
        "v4",
        provider.as_str(),
        query.title.trim().to_lowercase(),
        query.artist.trim().to_lowercase(),
        query.album.as_deref().unwrap_or("").trim().to_lowercase(),
        query.duration_sec.map(|d| d.round() as i64),
        query.query_text.as_deref().unwrap_or("").trim().to_lowercase(),
        query.youtube_video_id.as_deref().unwrap_or(""),
        query.youtube_match_confidence.as_deref().unwrap_or(""),
        // `null` and "" differ: an empty override searches without any artist.
        query.artist_text.as_deref().map(|a| a.trim().to_lowercase()),
        (duration_tolerance_sec * 10.0).round() as i64,
        has_secret
    ])
    .to_string()
}

pub struct LyricsSearchCache {
    file_path: PathBuf,
    entries: Mutex<HashMap<String, CacheEntry>>,
}

impl LyricsSearchCache {
    pub fn new(user_data_dir: &Path) -> Self {
        let file_path = user_data_dir.join("search-cache.json");
        let loaded: HashMap<String, CacheEntry> = read_json_or_default(&file_path, HashMap::new);
        Self {
            file_path,
            entries: Mutex::new(loaded),
        }
    }

    fn now_ms() -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0)
    }

    pub fn get(&self, key: &str) -> Option<CacheEntry> {
        let mut guard = self.entries.lock().ok()?;
        let entry = guard.get(key)?.clone();
        if Self::now_ms() - entry.cached_at_ms > CACHE_TTL_MS {
            guard.remove(key);
            return None;
        }
        Some(entry)
    }

    pub fn set(
        &self,
        key: String,
        provider: ProviderId,
        candidates: Vec<ProviderSearchCandidate>,
        instrumental_detected: bool,
    ) {
        if let Ok(mut guard) = self.entries.lock() {
            if guard.len() > 2500 {
                let cutoff = Self::now_ms() - CACHE_TTL_MS;
                guard.retain(|_, v| v.cached_at_ms >= cutoff);
            }
            guard.insert(
                key,
                CacheEntry {
                    provider,
                    candidates,
                    instrumental_detected,
                    cached_at_ms: Self::now_ms(),
                },
            );
            let _ = atomic_write_json(&self.file_path, &*guard);
        }
    }

    pub fn invalidate_providers(&self, providers: &[ProviderId]) {
        if let Ok(mut guard) = self.entries.lock() {
            guard.retain(|_, v| !providers.contains(&v.provider));
            let _ = atomic_write_json(&self.file_path, &*guard);
        }
    }
}
