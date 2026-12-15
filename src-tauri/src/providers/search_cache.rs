use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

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
/// The whole cache is one file, so it is not rewritten after every answer.
const WRITE_INTERVAL: Duration = Duration::from_secs(5);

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

#[derive(Default)]
struct Store {
    entries: HashMap<String, CacheEntry>,
    last_write: Option<Instant>,
    unwritten: bool,
}

pub struct LyricsSearchCache {
    file_path: PathBuf,
    store: Mutex<Store>,
}

impl LyricsSearchCache {
    pub fn new(user_data_dir: &Path) -> Self {
        let file_path = user_data_dir.join("search-cache.json");
        let loaded: HashMap<String, CacheEntry> = read_json_or_default(&file_path, HashMap::new);
        Self {
            file_path,
            store: Mutex::new(Store {
                entries: loaded,
                ..Store::default()
            }),
        }
    }

    fn write(&self, store: &mut Store) {
        let _ = atomic_write_json(&self.file_path, &store.entries);
        store.last_write = Some(Instant::now());
        store.unwritten = false;
    }

    /// Writes anything still held back. Call when a search or batch ends.
    pub fn flush(&self) {
        if let Ok(mut store) = self.store.lock() {
            if store.unwritten {
                self.write(&mut store);
            }
        }
    }

    fn now_ms() -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0)
    }

    pub fn get(&self, key: &str) -> Option<CacheEntry> {
        let mut store = self.store.lock().ok()?;
        let entry = store.entries.get(key)?.clone();
        if Self::now_ms() - entry.cached_at_ms > CACHE_TTL_MS {
            store.entries.remove(key);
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
        if let Ok(mut store) = self.store.lock() {
            if store.entries.len() > 2500 {
                let cutoff = Self::now_ms() - CACHE_TTL_MS;
                store.entries.retain(|_, v| v.cached_at_ms >= cutoff);
            }
            store.entries.insert(
                key,
                CacheEntry {
                    provider,
                    candidates,
                    instrumental_detected,
                    cached_at_ms: Self::now_ms(),
                },
            );
            store.unwritten = true;
            if store.last_write.is_none_or(|t| t.elapsed() >= WRITE_INTERVAL) {
                self.write(&mut store);
            }
        }
    }

    pub fn invalidate_providers(&self, providers: &[ProviderId]) {
        if let Ok(mut store) = self.store.lock() {
            store.entries.retain(|_, v| !providers.contains(&v.provider));
            self.write(&mut store);
        }
    }
}
