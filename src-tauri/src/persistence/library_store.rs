use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::types::TrackInfo;

use super::atomic_fs::{atomic_write_json, read_json_or_default};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersistedLibrary {
    pub version: u32,
    pub folders: Vec<String>,
    pub tracks: Vec<TrackInfo>,
}

impl Default for PersistedLibrary {
    fn default() -> Self {
        Self {
            version: 1,
            folders: Vec::new(),
            tracks: Vec::new(),
        }
    }
}

pub fn strip_plain_text_roles(track: &mut TrackInfo) {
    track.saved_line_roles = None;
    track.layer_role_status = None;
    track.ambiguous_role_options = None;
    for line in &mut track.active_lyrics.lines {
        line.roles = None;
    }
}

pub struct LibraryStore {
    file_path: PathBuf,
}

impl LibraryStore {
    pub fn new(user_data_dir: &Path) -> Self {
        Self {
            file_path: user_data_dir.join("library-cache.json"),
        }
    }

    pub fn load(&self) -> PersistedLibrary {
        read_json_or_default(&self.file_path, PersistedLibrary::default)
    }

    pub fn save(&self, folders: &[String], tracks: &[TrackInfo]) -> anyhow::Result<()> {
        let cleaned_tracks: Vec<TrackInfo> = tracks
            .iter()
            .cloned()
            .map(|mut t| {
                strip_plain_text_roles(&mut t);
                t
            })
            .collect();
        let data = PersistedLibrary {
            version: 1,
            folders: folders.to_vec(),
            tracks: cleaned_tracks,
        };
        atomic_write_json(&self.file_path, &data)
    }
}
