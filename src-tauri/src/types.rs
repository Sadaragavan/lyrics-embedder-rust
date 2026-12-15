use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AudioFormat {
    Flac,
    Opus,
    M4a,
    Mp3,
    Wav,
}

impl AudioFormat {
    pub fn from_extension(ext: &str) -> Option<Self> {
        match ext.trim_start_matches('.').to_ascii_lowercase().as_str() {
            "flac" => Some(Self::Flac),
            "opus" => Some(Self::Opus),
            "m4a" => Some(Self::M4a),
            "mp3" => Some(Self::Mp3),
            "wav" => Some(Self::Wav),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LyricType {
    Empty,
    Plain,
    Synced,
    Word,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LyricSourceKind {
    Embedded,
    Sidecar,
    Both,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LyricLayerRole {
    Primary,
    Translation,
    Romanization,
    Extra,
}

impl LyricLayerRole {
    pub fn priority(self) -> u8 {
        match self {
            Self::Primary => 0,
            Self::Translation => 1,
            Self::Romanization => 2,
            Self::Extra => 3,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CandidateColumnTargetRole {
    Primary,
    Translation,
    Romanization,
    Extra,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LayerRoleResolutionStatus {
    Ok,
    Unconfirmed,
    ChangedExternally,
    AmbiguousMove,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtraLyricTag {
    pub key: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackMetadata {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub album_artist: String,
    pub duration_sec: f64,
    pub track_number: Option<u32>,
    pub year: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LyricStatusBadge {
    pub lyric_type: LyricType,
    pub source: LyricSourceKind,
    pub has_embedded: bool,
    pub has_sidecar: bool,
    pub extra_tag_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AmbiguousRoleOption {
    pub label: String,
    pub line_roles: Vec<Vec<LyricLayerRole>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LyricLine {
    pub time_ms: Option<i64>,
    pub texts: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub roles: Option<Vec<LyricLayerRole>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unconfirmed: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LrcMetadataTag {
    pub key: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LyricDocument {
    #[serde(rename = "type")]
    pub lyric_type: LyricType,
    pub lines: Vec<LyricLine>,
    pub metadata: Vec<LrcMetadataTag>,
    pub offset_applied_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CandidateLayerColumn {
    pub id: String,
    pub label: String,
    pub suggested_role: CandidateColumnTargetRole,
    pub raw_lyrics: String,
    pub document: LyricDocument,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackInfo {
    pub id: String,
    pub file_path: String,
    pub file_name: String,
    pub folder_path: String,
    pub format: AudioFormat,
    pub file_size_bytes: u64,
    pub modified_at_ms: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sidecar_modified_at_ms: Option<i64>,
    pub metadata: TrackMetadata,
    pub embedded_lyrics_raw: Option<String>,
    pub extra_lyric_tags: Vec<ExtraLyricTag>,
    pub sidecar_lrc_path: Option<String>,
    pub sidecar_lyrics_raw: Option<String>,
    pub active_lyrics: LyricDocument,
    pub status: LyricStatusBadge,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_read_only: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub saved_line_roles: Option<Vec<Vec<LyricLayerRole>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub layer_role_status: Option<LayerRoleResolutionStatus>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ambiguous_role_options: Option<Vec<AmbiguousRoleOption>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub youtube_video_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub youtube_match_confidence: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub youtube_match_confirmed: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProviderId {
    #[serde(rename = "limusic")]
    Limusic,
    #[serde(rename = "lrclib")]
    Lrclib,
    #[serde(rename = "boidu")]
    Boidu,
    #[serde(rename = "unison")]
    Unison,
    #[serde(rename = "lyricsplus")]
    Lyricsplus,
    #[serde(rename = "netease")]
    Netease,
    #[serde(rename = "qqmusic")]
    Qqmusic,
    #[serde(rename = "kugou")]
    Kugou,
    #[serde(rename = "musixmatch")]
    Musixmatch,
    #[serde(rename = "ytmusic-lyrics")]
    YtmusicLyrics,
    #[serde(rename = "ytmusic-search")]
    YtmusicSearch,
}

impl ProviderId {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Limusic => "limusic",
            Self::Lrclib => "lrclib",
            Self::Boidu => "boidu",
            Self::Unison => "unison",
            Self::Lyricsplus => "lyricsplus",
            Self::Netease => "netease",
            Self::Qqmusic => "qqmusic",
            Self::Kugou => "kugou",
            Self::Musixmatch => "musixmatch",
            Self::YtmusicLyrics => "ytmusic-lyrics",
            Self::YtmusicSearch => "ytmusic-search",
        }
    }

    pub fn supports_word(self) -> bool {
        matches!(
            self,
            Self::Limusic
                | Self::Netease
                | Self::Qqmusic
                | Self::Kugou
                | Self::Lyricsplus
                | Self::Musixmatch
                | Self::Boidu
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderConfig {
    pub id: ProviderId,
    pub enabled: bool,
    pub priority: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderSearchQuery {
    pub title: String,
    pub artist: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub album: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_sec: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub query_text: Option<String>,
    /// Search-keyword override for the artist; scoring always uses `artist`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub artist_text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub youtube_video_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub youtube_match_confidence: Option<String>,
}

impl ProviderSearchQuery {
    /// The linked video, unless it is only a guess. A guess goes to Limusic alone, which
    /// has nothing else to look up by and flags the result for review.
    pub fn trusted_video_id(&self) -> Option<&str> {
        self.youtube_video_id
            .as_deref()
            .filter(|_| self.youtube_match_confidence.as_deref() != Some("unsure"))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderAttribution {
    pub display_name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderSearchCandidate {
    pub id: String,
    pub provider: ProviderId,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration_sec: Option<f64>,
    pub lyric_type: LyricType,
    pub raw_lyrics: String,
    pub document: LyricDocument,
    pub has_translation: bool,
    pub has_romanization: bool,
    pub instrumental: bool,
    pub likely_match: bool,
    pub check_reasons: Vec<String>,
    pub sources: Vec<ProviderId>,
    /// Ids of every result shown as this one because it is identical to it, itself included.
    #[serde(default)]
    pub merged_ids: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub layers: Option<Vec<CandidateLayerColumn>>,
    pub duration_diff_sec: Option<f64>,
    pub title_similarity: f64,
    pub artist_similarity: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version_mismatch: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub part_number_mismatch: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timestamp_sanity_issues: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attribution: Option<ProviderAttribution>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub video_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub credit_notes: Option<Vec<String>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderErrorCode {
    Network,
    Timeout,
    RateLimited,
    AuthRequired,
    CaptchaBlocked,
    /// The source cannot be reached from this network or region.
    RegionBlocked,
    NotSupported,
    ParseError,
    Unknown,
    Canceled,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderSearchResult {
    pub provider: ProviderId,
    pub ok: bool,
    pub candidates: Vec<ProviderSearchCandidate>,
    pub elapsed_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error_message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error_code: Option<ProviderErrorCode>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub instrumental_detected: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skipped_reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RetryProviderSearchResponse {
    pub result: ProviderSearchResult,
    pub merged_candidates: Vec<ProviderSearchCandidate>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderSearchProgressEvent {
    pub track_id: String,
    pub request_id: String,
    pub provider_result: ProviderSearchResult,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalSidecarCandidate {
    pub file_path: String,
    pub raw_lyrics: String,
    pub document: LyricDocument,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub layers: Option<Vec<CandidateLayerColumn>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line_roles: Option<Vec<Vec<LyricLayerRole>>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SaveMode {
    Embedded,
    Sidecar,
    Both,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LyricTextSize {
    Sm,
    Md,
    Lg,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemePreference {
    Dark,
    Light,
    System,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayerLookConfig {
    pub lyric_scale: f64,
    pub extra_scale: f64,
    pub motion_enabled: bool,
}

impl Default for PlayerLookConfig {
    fn default() -> Self {
        Self {
            lyric_scale: 1.0,
            extra_scale: 1.0,
            motion_enabled: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiSettings {
    pub base_url: String,
    pub model: String,
    pub target_language: String,
}

impl Default for AiSettings {
    fn default() -> Self {
        Self {
            base_url: "https://api.openai.com/v1".to_string(),
            model: "gpt-4o-mini".to_string(),
            target_language: "English".to_string(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AiTransformMode {
    Translate,
    Romanize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiTransformLineInput {
    pub index: usize,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiTransformRequest {
    pub track_id: String,
    pub mode: AiTransformMode,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_language: Option<String>,
    pub lines: Vec<AiTransformLineInput>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiTransformLineOutput {
    pub index: usize,
    pub output: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiTransformResult {
    pub track_id: String,
    pub mode: AiTransformMode,
    pub lines: Vec<AiTransformLineOutput>,
}

fn default_boidu_base_url() -> String {
    "https://api.betterlyrics.org".to_string()
}

/// One row of the priority list: a source and one lyric format it can return.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PriorityEntry {
    pub provider: ProviderId,
    pub format: LyricType,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    pub save_mode: SaveMode,
    pub keep_word_timestamps: bool,
    pub include_local_sidecar: bool,
    pub default_text_size: LyricTextSize,
    pub duration_tolerance_sec: f64,
    pub remove_extra_lyric_tags: bool,
    pub create_backup_on_write: bool,
    pub use_secure_dns: bool,
    pub theme: ThemePreference,
    pub player_look: PlayerLookConfig,
    pub providers: Vec<ProviderConfig>,
    /// Ranked source and format rows, best first.
    #[serde(default)]
    pub priority_order: Vec<PriorityEntry>,
    /// Lets a one-time settings update run exactly once on older files.
    #[serde(default)]
    pub settings_version: u32,
    pub has_musixmatch_token: bool,
    pub has_boidu_api_key: bool,
    #[serde(default = "default_boidu_base_url")]
    pub boidu_base_url: String,
    pub has_netease_cookie: bool,
    pub has_ai_api_key: bool,
    pub has_yt_music_cookies: bool,
    pub yt_music_show_sign_in_prompt: bool,
    pub ai_config: AiSettings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SecretKeyName {
    MusixmatchToken,
    BoiduApiKey,
    NeteaseCookie,
    AiApiKey,
    YtMusicCookies,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SecretsStatus {
    pub has_musixmatch_token: bool,
    pub has_boidu_api_key: bool,
    pub has_netease_cookie: bool,
    pub has_ai_api_key: bool,
    pub has_yt_music_cookies: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DraftEntry {
    pub track_id: String,
    pub file_path: String,
    pub raw_text: String,
    pub keep_word_timestamps: bool,
    pub updated_at_ms: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveResult {
    pub ok: bool,
    pub file_path: String,
    pub sidecar_lrc_path: Option<String>,
    pub wrote_embedded: bool,
    pub wrote_sidecar: bool,
    pub verified_type: LyricType,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error_message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub backup_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub warning_message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveTrackLyricsInput {
    pub file_path: String,
    pub raw_lyrics: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<SaveMode>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remove_extra_lyric_tags: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub create_backup: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line_roles: Option<Vec<Vec<LyricLayerRole>>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveTrackOutcome {
    pub result: SaveResult,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub updated_track: Option<TrackInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchProgressUpdate {
    pub total: usize,
    pub completed: usize,
    pub succeeded: usize,
    pub failed: usize,
    pub current_track_id: Option<String>,
    pub current_file_name: Option<String>,
}

/// One track's step in a batch fetch. `status` is `None` while it is being searched.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchTrackUpdate {
    pub track_id: String,
    pub status: Option<BatchFetchStatus>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider: Option<ProviderId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lyric_type: Option<LyricType>,
    /// How long the track took, once finished.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub elapsed_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BatchFetchStatus {
    Matched,
    NeedsReview,
    NoMatch,
    Error,
    Canceled,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchFetchItemResult {
    pub track_id: String,
    pub file_name: String,
    pub status: BatchFetchStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider: Option<ProviderId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lyric_type: Option<LyricType>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub raw_lyrics: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error_message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub review_reasons: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line_roles: Option<Vec<Vec<LyricLayerRole>>>,
    /// Sources first found to be unreachable from this network while searching this track.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub region_blocked: Option<Vec<ProviderId>>,
    /// The YouTube Music video this run chose for a track that had none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub youtube_match: Option<BatchVideoMatch>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchVideoMatch {
    pub video_id: String,
    pub title: String,
    pub artist: String,
    /// Sure picks are saved to the track; unsure ones are used for this run only.
    pub sure: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchSaveTrackInput {
    pub track_id: String,
    pub file_path: String,
    pub raw_lyrics: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<SaveMode>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line_roles: Option<Vec<Vec<LyricLayerRole>>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchSaveItemResult {
    pub track_id: String,
    pub file_name: String,
    pub file_path: String,
    pub result: SaveResult,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub updated_track: Option<TrackInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemovedLyricRecord {
    pub fingerprint: String,
    pub provider: ProviderId,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub lyric_type: LyricType,
    pub line_count: usize,
    pub snippet_lines: Vec<String>,
    pub removed_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoveLyricInput {
    pub raw_lyrics: String,
    pub provider: ProviderId,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub lyric_type: LyricType,
    pub line_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryScanStats {
    pub scanned: usize,
    pub updated: usize,
    pub added: usize,
    pub removed: usize,
    pub re_read: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryScanPayload {
    pub folders: Vec<String>,
    pub tracks: Vec<TrackInfo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stats: Option<LibraryScanStats>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryStatePayload {
    pub folders: Vec<String>,
    pub tracks: Vec<TrackInfo>,
    pub settings: AppSettings,
    pub drafts: std::collections::HashMap<String, DraftEntry>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub draft_roles: Option<std::collections::HashMap<String, Vec<Vec<LyricLayerRole>>>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddFolderDialogResult {
    pub canceled: bool,
    pub folders: Vec<String>,
    pub tracks: Vec<TrackInfo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stats: Option<LibraryScanStats>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchLyricsResponse {
    pub track_id: String,
    pub request_id: String,
    pub results: Vec<ProviderSearchResult>,
    pub merged_candidates: Vec<ProviderSearchCandidate>,
    pub local_sidecar: Option<LocalSidecarCandidate>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub canceled: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BlockedNetworkRequest {
    pub url: String,
    pub timestamp: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct YtmAuthStatus {
    pub signed_in: bool,
    pub show_prompt: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportLrcDialogResult {
    pub canceled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub raw_text: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportLyricsResult {
    pub canceled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file_path: Option<String>,
}
