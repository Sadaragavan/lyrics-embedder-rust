use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, RwLock};

use tokio::sync::{oneshot, Mutex};

use crate::auth::webview_session::ActiveWebviewAuth;
use crate::library::scanner::choose_lyrics;
use crate::lyrics::parse_lyrics_with_roles;
use crate::persistence::dpapi::{DpapiAdapter, SystemDpapiAdapter};
use crate::persistence::{
    DraftsStore, LayerRecordStore, LibraryStore, RemovedLyricsStore, SecretsStore, SettingsStore,
};
use crate::providers::http_client::ProviderHttpClient;
use crate::providers::search_cache::LyricsSearchCache;
use crate::services::batch_service::BatchService;
use crate::services::network_blocker::NetworkBlockerService;
use crate::types::{AppSettings, TrackInfo};

pub struct LibrarySnapshot {
    pub folders: Vec<String>,
    pub tracks: Vec<TrackInfo>,
    pub track_path_by_id: HashMap<String, PathBuf>,
}

pub struct AppState {
    pub user_data_dir: PathBuf,
    pub settings_store: SettingsStore,
    pub library_store: LibraryStore,
    pub drafts_store: DraftsStore,
    pub secrets_store: SecretsStore,
    pub layer_records: LayerRecordStore,
    pub removed_store: RemovedLyricsStore,
    pub search_cache: LyricsSearchCache,
    pub network_blocker: Arc<NetworkBlockerService>,
    pub http_client: ProviderHttpClient,
    pub batch_service: BatchService,
    pub library: RwLock<LibrarySnapshot>,
    pub active_searches: Mutex<HashMap<String, Arc<AtomicBool>>>,
    pub unload_waiters: Mutex<HashMap<String, Vec<oneshot::Sender<()>>>>,
    pub audio_writes: Mutex<()>,
    pub ytm_auth: Mutex<Option<ActiveWebviewAuth>>,
    pub mxm_auth: Mutex<Option<ActiveWebviewAuth>>,
    pub netease_auth: Mutex<Option<ActiveWebviewAuth>>,
}

impl AppState {
    pub fn initialize(user_data_dir: PathBuf) -> Self {
        let dpapi = Arc::new(SystemDpapiAdapter::new(&user_data_dir));
        Self::initialize_with_dpapi(user_data_dir, dpapi)
    }

    pub(crate) fn initialize_with_dpapi(user_data_dir: PathBuf, dpapi: Arc<dyn DpapiAdapter>) -> Self {
        let _ = std::fs::create_dir_all(&user_data_dir);
        let settings_store = SettingsStore::new(&user_data_dir);
        let library_store = LibraryStore::new(&user_data_dir);
        let drafts_store = DraftsStore::new(&user_data_dir, dpapi.clone());
        let secrets_store = SecretsStore::new(&user_data_dir, dpapi.clone());
        let layer_records = LayerRecordStore::new(&user_data_dir, dpapi);
        let removed_store = RemovedLyricsStore::new(&user_data_dir);
        let search_cache = LyricsSearchCache::new(&user_data_dir);

        let network_blocker = Arc::new(NetworkBlockerService::from_env());
        let http_client = ProviderHttpClient::new(network_blocker.clone());
        let batch_service = BatchService::new();

        let mut cached_lib = library_store.load();
        let mut path_map = HashMap::new();
        for t in &mut cached_lib.tracks {
            path_map.insert(t.id.clone(), PathBuf::from(&t.file_path));
            let embedded = t.embedded_lyrics_raw.as_deref().unwrap_or_default();
            let sidecar = t.sidecar_lyrics_raw.as_deref().unwrap_or_default();
            let (raw, doc) = choose_lyrics(t.format, embedded, sidecar);
            if !doc.lines.is_empty() {
                let (roles, status) = layer_records.resolve_for_track(&t.file_path, raw, &doc);
                t.active_lyrics = roles.as_ref().map_or(doc, |roles| parse_lyrics_with_roles(raw, roles));
                t.saved_line_roles = roles;
                t.layer_role_status = Some(status);
                t.status.lyric_type = t.active_lyrics.lyric_type;
            }
        }

        Self {
            user_data_dir,
            settings_store,
            library_store,
            drafts_store,
            secrets_store,
            layer_records,
            removed_store,
            search_cache,
            network_blocker,
            http_client,
            batch_service,
            library: RwLock::new(LibrarySnapshot {
                folders: cached_lib.folders,
                tracks: cached_lib.tracks,
                track_path_by_id: path_map,
            }),
            active_searches: Mutex::new(HashMap::new()),
            unload_waiters: Mutex::new(HashMap::new()),
            audio_writes: Mutex::new(()),
            ytm_auth: Mutex::new(None),
            mxm_auth: Mutex::new(None),
            netease_auth: Mutex::new(None),
        }
    }

    pub fn effective_settings(&self) -> AppSettings {
        let mut s = self.settings_store.load();
        let flags = self.secrets_store.get_status();
        s.has_musixmatch_token = flags.has_musixmatch_token;
        s.has_boidu_api_key = flags.has_boidu_api_key;
        s.has_netease_cookie = flags.has_netease_cookie;
        s.has_ai_api_key = flags.has_ai_api_key;
        s.has_yt_music_cookies = flags.has_yt_music_cookies;
        s
    }

    pub fn update_library(&self, folders: Vec<String>, tracks: Vec<TrackInfo>) -> anyhow::Result<()> {
        self.library_store.save(&folders, &tracks)?;
        let mut path_map = HashMap::new();
        for t in &tracks {
            path_map.insert(t.id.clone(), PathBuf::from(&t.file_path));
        }
        if let Ok(mut g) = self.library.write() {
            g.folders = folders;
            g.tracks = tracks;
            g.track_path_by_id = path_map;
        }
        Ok(())
    }

    pub fn upsert_track(&self, track: TrackInfo) -> anyhow::Result<()> {
        let (mut folders, mut tracks) = {
            let g = self
                .library
                .read()
                .map_err(|_| anyhow::anyhow!("Library lock poisoned"))?;
            (g.folders.clone(), g.tracks.clone())
        };
        let _ = &mut folders;
        if let Some(pos) = tracks.iter().position(|t| t.id == track.id) {
            tracks[pos] = track;
        } else {
            tracks.push(track);
        }
        self.update_library(folders, tracks)
    }
}
