pub mod boidu;
pub mod kugou;
pub mod limusic;
pub mod local_sidecar;
pub mod lrclib;
pub mod lyricsplus;
pub mod musixmatch;
pub mod musixmatch_signing;
pub mod netease;
pub mod qqmusic;
pub mod unison;
pub mod ytmusic_innertube;

use crate::persistence::ResolvedSecrets;
use crate::providers::http_client::{HttpError, HttpErrorKind, ProviderHttpClient};
use crate::types::{ProviderErrorCode, ProviderId, ProviderSearchCandidate, ProviderSearchQuery};

pub type ProviderResult = Result<(Vec<ProviderSearchCandidate>, bool), (ProviderErrorCode, String)>;

/// Returns an offline-test override URL from `env_key` when present, otherwise `default`.
pub fn env_endpoint(env_key: &str, default: &str) -> String {
    std::env::var(env_key)
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| default.to_string())
}

pub fn map_http_err(err: HttpError) -> (ProviderErrorCode, String) {
    let code = match err.kind {
        HttpErrorKind::Blocked => ProviderErrorCode::Network,
        HttpErrorKind::ConnectTimeout | HttpErrorKind::Timeout => ProviderErrorCode::Timeout,
        HttpErrorKind::Status(429) => ProviderErrorCode::RateLimited,
        HttpErrorKind::Status(401 | 403) => ProviderErrorCode::AuthRequired,
        HttpErrorKind::Status(_) | HttpErrorKind::Network(_) => ProviderErrorCode::Network,
        HttpErrorKind::Parse(_) => ProviderErrorCode::ParseError,
    };
    (code, err.message)
}

/// For sources that some regions block: a connection that never gets through, or an HTTP
/// 403/451, is reported as such so the app can switch the source off.
pub fn map_regional_err(err: HttpError) -> (ProviderErrorCode, String) {
    let blocked_here = !matches!(err.kind, HttpErrorKind::Blocked)
        && (err.is_connect_or_dns_failure()
            || matches!(err.kind, HttpErrorKind::Status(403 | 451)));
    if blocked_here {
        (ProviderErrorCode::RegionBlocked, err.message)
    } else {
        map_http_err(err)
    }
}

pub async fn dispatch_provider(
    id: ProviderId,
    query: &ProviderSearchQuery,
    duration_tolerance_sec: f64,
    boidu_base_url: Option<&str>,
    secrets: &ResolvedSecrets,
    http: &ProviderHttpClient,
) -> ProviderResult {
    match id {
        ProviderId::Limusic => limusic::search(query, duration_tolerance_sec, http).await,
        ProviderId::Lrclib => lrclib::search(query, duration_tolerance_sec, http).await,
        ProviderId::Boidu => {
            boidu::search(query, duration_tolerance_sec, boidu_base_url, secrets, http).await
        }
        ProviderId::Unison => unison::search(query, duration_tolerance_sec, http).await,
        ProviderId::Lyricsplus => lyricsplus::search(query, duration_tolerance_sec, http).await,
        ProviderId::Netease => netease::search(query, duration_tolerance_sec, secrets, http).await,
        ProviderId::Qqmusic => qqmusic::search(query, duration_tolerance_sec, http).await,
        ProviderId::Kugou => kugou::search(query, duration_tolerance_sec, http).await,
        ProviderId::Musixmatch => musixmatch::search(query, duration_tolerance_sec, secrets, http).await,
        ProviderId::YtmusicLyrics => {
            ytmusic_innertube::search_lyrics(query, duration_tolerance_sec, secrets, http).await
        }
        ProviderId::YtmusicSearch => {
            ytmusic_innertube::search_videos(query, duration_tolerance_sec, secrets, http).await
        }
    }
}
