use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

use crate::audio::path_auth::normalize_path_for_compare;
use crate::lyrics::{compute_lyric_fingerprint, serialize_lyrics};
use crate::types::{LayerRoleResolutionStatus, LyricDocument, LyricLayerRole};

use super::atomic_fs::atomic_write_bytes;
use super::dpapi::DpapiAdapter;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LayerRecordEntry {
    pub content_hash: String,
    pub line_roles: Vec<Vec<LyricLayerRole>>,
    pub updated_at_ms: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LayerRecordsMap {
    records: HashMap<String, LayerRecordEntry>,
}

pub struct LayerRecordStore {
    file_path: PathBuf,
    dpapi: Arc<dyn DpapiAdapter>,
    lock: Mutex<()>,
}

impl LayerRecordStore {
    pub fn new(user_data_dir: &Path, dpapi: Arc<dyn DpapiAdapter>) -> Self {
        Self {
            file_path: user_data_dir.join("layer-records.enc.bin"),
            dpapi,
            lock: Mutex::new(()),
        }
    }

    fn normalize_key(file_path: &str) -> String {
        normalize_path_for_compare(Path::new(file_path))
    }

    fn load_map(&self) -> Result<LayerRecordsMap, String> {
        let enc = match std::fs::read(&self.file_path) {
            Ok(enc) => enc,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                return Ok(LayerRecordsMap::default())
            }
            Err(err) => return Err(err.to_string()),
        };
        let plain = self.dpapi.unprotect(&enc).map_err(|e| format!("{e}"))?;
        serde_json::from_slice(&plain).map_err(|e| format!("{e}"))
    }

    fn save_map(&self, map: &LayerRecordsMap) -> anyhow::Result<()> {
        let plain = serde_json::to_vec(map)?;
        let enc = self.dpapi.protect(&plain)?;
        atomic_write_bytes(&self.file_path, &enc)?;
        Ok(())
    }

    pub fn save_record(
        &self,
        file_path: &str,
        raw_lyrics: &str,
        line_roles: Vec<Vec<LyricLayerRole>>,
    ) -> anyhow::Result<()> {
        let _guard = self
            .lock
            .lock()
            .map_err(|_| anyhow::anyhow!("Layer record store lock error."))?;
        let mut map = self.load_map().map_err(anyhow::Error::msg)?;
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        map.records.insert(
            Self::normalize_key(file_path),
            LayerRecordEntry {
                content_hash: compute_lyric_fingerprint(raw_lyrics),
                line_roles,
                updated_at_ms: now_ms,
            },
        );
        self.save_map(&map)
    }

    pub fn resolve_for_track(
        &self,
        file_path: &str,
        raw_lyrics: &str,
        doc: &LyricDocument,
    ) -> (Option<Vec<Vec<LyricLayerRole>>>, LayerRoleResolutionStatus) {
        let is_multi_layer = doc.lines.iter().any(|l| l.texts.len() > 1);
        let Ok(map) = self.load_map() else {
            return if is_multi_layer {
                (None, LayerRoleResolutionStatus::Unconfirmed)
            } else {
                (None, LayerRoleResolutionStatus::Ok)
            };
        };

        let key = Self::normalize_key(file_path);
        #[cfg(target_os = "windows")]
        let entry = map
            .records
            .get(&key)
            .or_else(|| map.records.get(&format!(r"\\?\{key}")));
        #[cfg(not(target_os = "windows"))]
        let entry = map.records.get(&key);
        let Some(entry) = entry else {
            return if is_multi_layer {
                (None, LayerRoleResolutionStatus::Unconfirmed)
            } else {
                (None, LayerRoleResolutionStatus::Ok)
            };
        };

        let current_hash = compute_lyric_fingerprint(raw_lyrics);
        let shape_matches = entry.line_roles.len() == doc.lines.len()
            && entry
                .line_roles
                .iter()
                .zip(&doc.lines)
                .all(|(roles, line)| roles.len() == line.texts.len());
        if entry.content_hash == current_hash && shape_matches {
            return (
                Some(entry.line_roles.clone()),
                LayerRoleResolutionStatus::Ok,
            );
        }

        // Also match serialized canonical fingerprint if whitespace differed
        let canon = serialize_lyrics(doc, true);
        if entry.content_hash == compute_lyric_fingerprint(&canon) && shape_matches {
            return (
                Some(entry.line_roles.clone()),
                LayerRoleResolutionStatus::Ok,
            );
        }

        if is_multi_layer {
            (None, LayerRoleResolutionStatus::ChangedExternally)
        } else {
            (None, LayerRoleResolutionStatus::Ok)
        }
    }
}
