use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::lyrics::{attach_line_roles, compute_lyric_fingerprint, serialize_lyrics};
use crate::types::{
    LayerRoleResolutionStatus, LyricDocument, LyricLayerRole,
};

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
}

impl LayerRecordStore {
    pub fn new(user_data_dir: &Path, dpapi: Arc<dyn DpapiAdapter>) -> Self {
        Self {
            file_path: user_data_dir.join("layer-records.enc.bin"),
            dpapi,
        }
    }

    fn normalize_key(file_path: &str) -> String {
        file_path.replace('/', "\\").to_ascii_lowercase()
    }

    fn load_map(&self) -> Result<LayerRecordsMap, String> {
        let Ok(enc) = std::fs::read(&self.file_path) else {
            return Ok(LayerRecordsMap::default());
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
        let mut map = self.load_map().unwrap_or_default();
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
        let Some(entry) = map.records.get(&key) else {
            return if is_multi_layer {
                (None, LayerRoleResolutionStatus::Unconfirmed)
            } else {
                (None, LayerRoleResolutionStatus::Ok)
            };
        };

        let current_hash = compute_lyric_fingerprint(raw_lyrics);
        if entry.content_hash == current_hash && entry.line_roles.len() == doc.lines.len() {
            return (Some(entry.line_roles.clone()), LayerRoleResolutionStatus::Ok);
        }

        // Also match serialized canonical fingerprint if whitespace differed
        let canon = serialize_lyrics(doc, true);
        if entry.content_hash == compute_lyric_fingerprint(&canon)
            && entry.line_roles.len() == doc.lines.len()
        {
            return (Some(entry.line_roles.clone()), LayerRoleResolutionStatus::Ok);
        }

        let _ = attach_line_roles;
        if is_multi_layer {
            (None, LayerRoleResolutionStatus::ChangedExternally)
        } else {
            (None, LayerRoleResolutionStatus::Ok)
        }
    }
}
