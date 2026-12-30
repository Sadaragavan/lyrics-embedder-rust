use std::collections::HashMap;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

use crate::types::{DraftEntry, LyricLayerRole};

use super::atomic_fs::atomic_write_bytes;
use super::dpapi::DpapiAdapter;

#[derive(Deserialize, Serialize)]
pub struct StoredDraft {
    pub entry: DraftEntry,
    pub line_roles: Option<Vec<Vec<LyricLayerRole>>>,
}

pub struct DraftsStore {
    file_path: PathBuf,
    legacy_path: PathBuf,
    dpapi: Arc<dyn DpapiAdapter>,
    lock: Mutex<()>,
}

impl DraftsStore {
    pub fn new(user_data_dir: &Path, dpapi: Arc<dyn DpapiAdapter>) -> Self {
        Self {
            file_path: user_data_dir.join("drafts.enc.bin"),
            legacy_path: user_data_dir.join("drafts.json"),
            dpapi,
            lock: Mutex::new(()),
        }
    }

    pub fn load(&self) -> anyhow::Result<HashMap<String, StoredDraft>> {
        let _guard = self
            .lock
            .lock()
            .map_err(|_| anyhow::anyhow!("Draft store lock error."))?;
        self.read_drafts()
    }

    fn read_drafts(&self) -> anyhow::Result<HashMap<String, StoredDraft>> {
        match std::fs::read(&self.file_path) {
            Ok(bytes) => return Ok(serde_json::from_slice(&self.dpapi.unprotect(&bytes)?)?),
            Err(err) if err.kind() == ErrorKind::NotFound => {}
            Err(err) => return Err(err.into()),
        }
        match std::fs::read(&self.legacy_path) {
            Ok(bytes) => {
                let legacy: HashMap<String, DraftEntry> = serde_json::from_slice(&bytes)?;
                Ok(legacy
                    .into_iter()
                    .map(|(id, entry)| {
                        (
                            id,
                            StoredDraft {
                                entry,
                                line_roles: None,
                            },
                        )
                    })
                    .collect())
            }
            Err(err) if err.kind() == ErrorKind::NotFound => Ok(HashMap::new()),
            Err(err) => Err(err.into()),
        }
    }

    fn write_drafts(&self, drafts: &HashMap<String, StoredDraft>) -> anyhow::Result<()> {
        let encrypted = self.dpapi.protect(&serde_json::to_vec(drafts)?)?;
        atomic_write_bytes(&self.file_path, &encrypted)?;
        // After migration only the encrypted store is authoritative.
        let _ = std::fs::remove_file(&self.legacy_path);
        Ok(())
    }

    pub fn save_draft(
        &self,
        entry: DraftEntry,
        line_roles: Option<Vec<Vec<LyricLayerRole>>>,
    ) -> anyhow::Result<()> {
        let _guard = self
            .lock
            .lock()
            .map_err(|_| anyhow::anyhow!("Draft store lock error."))?;
        let mut drafts = self.read_drafts()?;
        drafts.insert(entry.track_id.clone(), StoredDraft { entry, line_roles });
        self.write_drafts(&drafts)
    }

    pub fn delete_draft(&self, track_id: &str) -> anyhow::Result<()> {
        self.delete_if(track_id, |_| true)
    }

    pub fn delete_saved_draft(
        &self,
        track_id: &str,
        raw: &str,
        roles: Option<&[Vec<LyricLayerRole>]>,
    ) -> anyhow::Result<()> {
        self.delete_if(track_id, |draft| {
            draft.entry.raw_text == raw
                && (draft.line_roles.is_none() || draft.line_roles.as_deref() == roles)
        })
    }

    fn delete_if(
        &self,
        track_id: &str,
        matches: impl FnOnce(&StoredDraft) -> bool,
    ) -> anyhow::Result<()> {
        let _guard = self
            .lock
            .lock()
            .map_err(|_| anyhow::anyhow!("Draft store lock error."))?;
        let mut drafts = self.read_drafts()?;
        if drafts.get(track_id).is_some_and(matches) {
            drafts.remove(track_id);
            self.write_drafts(&drafts)?;
        }
        Ok(())
    }
}
