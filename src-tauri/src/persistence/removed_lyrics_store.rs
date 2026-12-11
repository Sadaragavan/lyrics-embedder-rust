use std::collections::HashSet;
use std::path::{Path, PathBuf};

use crate::lyrics::{compute_lyric_fingerprint, extract_snippet_lines, REMOVED_LYRICS_MAX_RECORDS};
use crate::types::{ProviderSearchResult, RemoveLyricInput, RemovedLyricRecord};

use super::atomic_fs::{atomic_write_json, read_json_or_default};

pub struct RemovedLyricsStore {
    file_path: PathBuf,
}

impl RemovedLyricsStore {
    pub fn new(user_data_dir: &Path) -> Self {
        Self {
            file_path: user_data_dir.join("removed-lyrics.json"),
        }
    }

    pub fn list(&self) -> Vec<RemovedLyricRecord> {
        read_json_or_default(&self.file_path, Vec::new)
    }

    pub fn fingerprints(&self) -> HashSet<String> {
        self.list().into_iter().map(|r| r.fingerprint).collect()
    }

    pub fn add(&self, input: RemoveLyricInput) -> anyhow::Result<Vec<RemovedLyricRecord>> {
        let fp = compute_lyric_fingerprint(&input.raw_lyrics);
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        let mut list = self.list();
        list.retain(|r| r.fingerprint != fp);
        list.insert(
            0,
            RemovedLyricRecord {
                fingerprint: fp,
                provider: input.provider,
                title: input.title,
                artist: input.artist,
                album: input.album,
                lyric_type: input.lyric_type,
                line_count: input.line_count,
                snippet_lines: extract_snippet_lines(&input.raw_lyrics),
                removed_at: now,
            },
        );
        if list.len() > REMOVED_LYRICS_MAX_RECORDS {
            list.truncate(REMOVED_LYRICS_MAX_RECORDS);
        }
        atomic_write_json(&self.file_path, &list)?;
        Ok(list)
    }

    pub fn restore(&self, fps: &[String]) -> anyhow::Result<Vec<RemovedLyricRecord>> {
        let drop_set: HashSet<&str> = fps.iter().map(|s| s.as_str()).collect();
        let mut list = self.list();
        list.retain(|r| !drop_set.contains(r.fingerprint.as_str()));
        atomic_write_json(&self.file_path, &list)?;
        Ok(list)
    }

    pub fn restore_all(&self) -> anyhow::Result<Vec<RemovedLyricRecord>> {
        let empty: Vec<RemovedLyricRecord> = Vec::new();
        atomic_write_json(&self.file_path, &empty)?;
        Ok(empty)
    }

    pub fn filter_result(
        &self,
        blocked: &HashSet<String>,
        mut result: ProviderSearchResult,
    ) -> ProviderSearchResult {
        if blocked.is_empty() || result.candidates.is_empty() {
            return result;
        }
        result.candidates.retain(|c| {
            c.raw_lyrics.trim().is_empty() || !blocked.contains(&compute_lyric_fingerprint(&c.raw_lyrics))
        });
        result
    }
}
