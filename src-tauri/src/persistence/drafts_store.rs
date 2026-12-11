use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::types::DraftEntry;

use super::atomic_fs::{atomic_write_json, read_json_or_default};

pub struct DraftsStore {
    file_path: PathBuf,
}

impl DraftsStore {
    pub fn new(user_data_dir: &Path) -> Self {
        Self {
            file_path: user_data_dir.join("drafts.json"),
        }
    }

    pub fn load(&self) -> HashMap<String, DraftEntry> {
        read_json_or_default(&self.file_path, HashMap::new)
    }

    pub fn save_draft(&self, entry: DraftEntry) -> anyhow::Result<()> {
        let mut all = self.load();
        all.insert(entry.track_id.clone(), entry);
        atomic_write_json(&self.file_path, &all)
    }

    pub fn delete_draft(&self, track_id: &str) -> anyhow::Result<()> {
        let mut all = self.load();
        if all.remove(track_id).is_some() {
            atomic_write_json(&self.file_path, &all)?;
        }
        Ok(())
    }
}
