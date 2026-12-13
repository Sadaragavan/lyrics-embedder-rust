use std::collections::HashSet;
use std::path::{Path, PathBuf};

use url::Url;

use crate::types::{
    AiSettings, AppSettings, LyricTextSize, LyricType, PlayerLookConfig, PriorityEntry,
    ProviderConfig, ProviderId, SaveMode, ThemePreference,
};

use super::atomic_fs::{atomic_write_json, read_json_or_default};

pub const DEFAULT_PROVIDER_ORDER: &[ProviderId] = &[
    ProviderId::Limusic,
    ProviderId::Netease,
    ProviderId::Lyricsplus,
    ProviderId::Boidu,
    ProviderId::Qqmusic,
    ProviderId::Kugou,
    ProviderId::Unison,
    ProviderId::Lrclib,
    ProviderId::YtmusicLyrics,
    ProviderId::Musixmatch,
    ProviderId::YtmusicSearch,
];

/// Settings files older than this get the current priority list and source switches once.
pub const SETTINGS_VERSION: u32 = 2;

const PRIORITY_FORMATS: [LyricType; 3] = [LyricType::Word, LyricType::Synced, LyricType::Plain];

/// Whether `id` can return lyrics in `format`.
fn provider_has_format(id: ProviderId, format: LyricType) -> bool {
    match format {
        LyricType::Word => !matches!(
            id,
            ProviderId::Lrclib | ProviderId::YtmusicLyrics | ProviderId::YtmusicSearch
        ),
        LyricType::Synced => id != ProviderId::YtmusicSearch,
        LyricType::Plain => !matches!(
            id,
            ProviderId::Lyricsplus | ProviderId::Boidu | ProviderId::YtmusicSearch
        ),
        LyricType::Empty => false,
    }
}

/// Every word-by-word source first, then every synced one, then plain text.
pub fn default_priority_order() -> Vec<PriorityEntry> {
    PRIORITY_FORMATS
        .iter()
        .flat_map(|&format| {
            DEFAULT_PROVIDER_ORDER
                .iter()
                .filter(move |&&id| provider_has_format(id, format))
                .map(move |&provider| PriorityEntry { provider, format })
        })
        .collect()
}

/// Drops unsupported or repeated rows, adds missing ones, and keeps each Limusic row ahead of
/// every other row of the same format.
fn normalize_priority_order(order: &[PriorityEntry]) -> Vec<PriorityEntry> {
    let mut seen = HashSet::new();
    let mut rows: Vec<PriorityEntry> = order
        .iter()
        .chain(default_priority_order().iter())
        .copied()
        .filter(|e| e.provider != ProviderId::Limusic)
        .filter(|e| provider_has_format(e.provider, e.format) && seen.insert(*e))
        .collect();
    for format in PRIORITY_FORMATS {
        let at = rows.iter().position(|e| e.format == format).unwrap_or(rows.len());
        rows.insert(
            at,
            PriorityEntry {
                provider: ProviderId::Limusic,
                format,
            },
        );
    }
    rows
}

pub const DEFAULT_BOIDU_BASE_URL: &str = "https://api.betterlyrics.org";

pub fn default_provider_enabled(id: ProviderId) -> bool {
    !matches!(id, ProviderId::Musixmatch | ProviderId::YtmusicSearch)
}

pub fn validate_ai_base_url(raw_url: &str) -> Option<String> {
    let trimmed = raw_url.trim();
    if trimmed.is_empty() || trimmed.contains('\0') {
        return None;
    }
    let parsed = Url::parse(trimmed).ok()?;
    if !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.query().is_some()
        || parsed.fragment().is_some()
    {
        return None;
    }
    let scheme = parsed.scheme();
    if scheme == "https" {
        return Some(trimmed.trim_end_matches('/').to_string());
    }
    if scheme == "http" {
        if let Some(host) = parsed.host_str() {
            let h = host.to_ascii_lowercase();
            if matches!(h.as_str(), "localhost" | "127.0.0.1" | "::1" | "[::1]") {
                return Some(trimmed.trim_end_matches('/').to_string());
            }
        }
    }
    None
}

/// Validates and normalizes an optional self-hosted Better Lyrics (Boidu) base URL.
/// Permits `https://...` and local `http://localhost` / `http://127.0.0.1`, stripping trailing slashes
/// or an optional trailing `/getLyrics` suffix cleanly.
pub fn validate_boidu_base_url(raw_url: &str) -> Option<String> {
    let mut base = validate_ai_base_url(raw_url)?;
    loop {
        let trimmed = base.trim_end_matches('/').to_string();
        if let Some(prefix_len) = trimmed
            .to_ascii_lowercase()
            .strip_suffix("/getlyrics")
            .map(|p| p.len())
        {
            base = trimmed[..prefix_len].to_string();
        } else {
            base = trimmed;
            break;
        }
    }
    if base.is_empty() {
        return None;
    }
    Some(base)
}

pub fn create_default_providers() -> Vec<ProviderConfig> {
    DEFAULT_PROVIDER_ORDER
        .iter()
        .enumerate()
        .map(|(i, id)| ProviderConfig {
            id: *id,
            enabled: default_provider_enabled(*id),
            priority: (i + 1) as u32,
        })
        .collect()
}

pub fn create_default_settings() -> AppSettings {
    AppSettings {
        save_mode: SaveMode::Embedded,
        keep_word_timestamps: true,
        include_local_sidecar: true,
        default_text_size: LyricTextSize::Sm,
        duration_tolerance_sec: 5.0,
        remove_extra_lyric_tags: true,
        create_backup_on_write: false,
        use_secure_dns: false,
        theme: ThemePreference::Dark,
        player_look: PlayerLookConfig::default(),
        providers: create_default_providers(),
        priority_order: default_priority_order(),
        settings_version: SETTINGS_VERSION,
        has_musixmatch_token: false,
        has_boidu_api_key: false,
        boidu_base_url: DEFAULT_BOIDU_BASE_URL.to_string(),
        has_netease_cookie: false,
        has_ai_api_key: false,
        has_yt_music_cookies: false,
        yt_music_show_sign_in_prompt: true,
        ai_config: AiSettings::default(),
    }
}

pub fn sanitize_settings(mut settings: AppSettings) -> AppSettings {
    settings.duration_tolerance_sec = settings.duration_tolerance_sec.clamp(0.0, 60.0);
    settings.player_look.lyric_scale = settings.player_look.lyric_scale.clamp(0.6, 2.2);
    settings.player_look.extra_scale = settings.player_look.extra_scale.clamp(0.6, 2.2);

    if validate_ai_base_url(&settings.ai_config.base_url).is_none() {
        settings.ai_config.base_url = AiSettings::default().base_url;
    } else if let Some(valid) = validate_ai_base_url(&settings.ai_config.base_url) {
        settings.ai_config.base_url = valid;
    }
    settings.boidu_base_url = validate_boidu_base_url(&settings.boidu_base_url)
        .unwrap_or_else(|| DEFAULT_BOIDU_BASE_URL.to_string());
    if settings.ai_config.model.trim().is_empty() {
        settings.ai_config.model = AiSettings::default().model;
    }
    if settings.ai_config.target_language.trim().is_empty() {
        settings.ai_config.target_language = AiSettings::default().target_language;
    }

    let mut seen = HashSet::new();
    let mut normalized_providers = Vec::new();
    for p in settings.providers {
        if seen.insert(p.id) {
            normalized_providers.push(p);
        }
    }
    for id in DEFAULT_PROVIDER_ORDER {
        if seen.insert(*id) {
            normalized_providers.push(ProviderConfig {
                id: *id,
                enabled: default_provider_enabled(*id),
                priority: (normalized_providers.len() + 1) as u32,
            });
        }
    }
    let outdated = settings.settings_version < SETTINGS_VERSION;
    if outdated {
        settings.priority_order.clear();
        settings.settings_version = SETTINGS_VERSION;
    }
    settings.priority_order = normalize_priority_order(&settings.priority_order);
    for p in &mut normalized_providers {
        match p.id {
            // Limusic is always on; Musixmatch stays off until it works again.
            ProviderId::Limusic => p.enabled = true,
            ProviderId::Musixmatch => p.enabled = false,
            ProviderId::Netease | ProviderId::Qqmusic if outdated => p.enabled = true,
            _ => {}
        }
    }
    normalized_providers.sort_by_key(|p| {
        settings
            .priority_order
            .iter()
            .position(|e| e.provider == p.id)
            .unwrap_or(usize::MAX)
    });
    for (idx, p) in normalized_providers.iter_mut().enumerate() {
        p.priority = (idx + 1) as u32;
    }
    settings.providers = normalized_providers;
    settings
}

pub struct SettingsStore {
    file_path: PathBuf,
}

impl SettingsStore {
    pub fn new(user_data_dir: &Path) -> Self {
        Self {
            file_path: user_data_dir.join("settings.json"),
        }
    }

    pub fn load(&self) -> AppSettings {
        let loaded = read_json_or_default(&self.file_path, create_default_settings);
        sanitize_settings(loaded)
    }

    pub fn save(&self, settings: AppSettings) -> anyhow::Result<AppSettings> {
        let clean = sanitize_settings(settings);
        atomic_write_json(&self.file_path, &clean)?;
        Ok(clean)
    }
}
