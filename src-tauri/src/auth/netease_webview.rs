use std::path::Path;
use std::sync::Arc;

use tauri::AppHandle;

use crate::logging;
use crate::state::AppState;
use crate::types::{AppSettings, ProviderId, SecretKeyName};

use super::webview_session::{
    clear_isolated_webview_profile, run_webview_cookie_session, CookiePair, WebviewSessionSpec,
};

const NETEASE_LOGIN_LABEL: &str = "netease-login";
const NETEASE_PROFILE_DIR: &str = "netease-webview";
const NETEASE_CLEAR_MARKER: &str = ".netease-clear-pending";
const NETEASE_LOGIN_URL: &str = "https://music.163.com/#/login";

/// Normalizes a raw `MUSIC_U` token or pasted Cookie header containing `MUSIC_U=...`,
/// rejecting CR/LF/control chars, empty `MUSIC_U`, and unrelated NetEase cookies (e.g. `NMTID`).
pub fn normalize_netease_music_u(raw: &str) -> Result<String, String> {
    if raw
        .chars()
        .any(|c| c == '\r' || c == '\n' || c.is_control())
    {
        return Err("NetEase cookie cannot contain CR, LF, or control characters.".to_string());
    }

    let mut s = raw.trim();
    if s.len() >= 7 && s[..7].eq_ignore_ascii_case("cookie:") {
        s = s[7..].trim();
    }
    if s.is_empty() {
        return Err("NetEase MUSIC_U cookie is empty.".to_string());
    }

    if s.contains('=') {
        let mut matched_music_u: Option<&str> = None;
        for part in s.split(';') {
            let trimmed_part = part.trim();
            if let Some((k, v)) = trimmed_part.split_once('=') {
                if k.trim() == "MUSIC_U" {
                    matched_music_u = Some(v.trim());
                    break;
                }
            }
        }
        let Some(val) = matched_music_u else {
            return Err(
                "No MUSIC_U cookie found. Paste your MUSIC_U value or a Cookie string containing MUSIC_U=..."
                    .to_string(),
            );
        };
        if val.is_empty() || val.chars().any(char::is_whitespace) {
            return Err("MUSIC_U cookie value is empty or invalid.".to_string());
        }
        return Ok(val.to_string());
    }

    if s.chars().any(|c| c.is_whitespace() || c == ';') {
        return Err("NetEase MUSIC_U token cannot contain whitespace or semicolons.".to_string());
    }
    Ok(s.to_string())
}

pub fn extract_netease_music_u_cookie(cookies: &[CookiePair]) -> Option<String> {
    let mut relevant: Vec<&CookiePair> = cookies
        .iter()
        .filter(|c| {
            let d = c.domain.trim_start_matches('.').to_ascii_lowercase();
            d == "music.163.com" || d == "163.com"
        })
        .collect();

    // Prefer subdomain-specific music.163.com over broader 163.com if both appear
    relevant.sort_by_key(|c| {
        c.domain
            .trim_start_matches('.')
            .eq_ignore_ascii_case("music.163.com")
    });

    for c in relevant.into_iter().rev() {
        if c.name == "MUSIC_U" {
            if let Ok(normalized) = normalize_netease_music_u(&c.value) {
                return Some(normalized);
            }
        }
    }
    None
}

pub async fn mark_and_clear_netease_webview(app: &AppHandle, user_data_dir: &Path) {
    clear_isolated_webview_profile(
        app,
        user_data_dir,
        NETEASE_LOGIN_LABEL,
        NETEASE_PROFILE_DIR,
        NETEASE_CLEAR_MARKER,
    )
    .await;
}

/// Opens a native 960x720 Edge WebView2 sign-in window (`music.163.com/#/login`) in its own
/// isolated data directory, capturing the `HttpOnly` `MUSIC_U` cookie via UI-thread WebView2
/// cookie reads once login completes.
pub async fn sign_in_netease_via_webview(
    app: &AppHandle,
    state: &Arc<AppState>,
) -> Result<(bool, AppSettings), String> {
    let previous_cookie = state
        .secrets_store
        .get_resolved()
        .netease_cookie
        .and_then(|c| normalize_netease_music_u(&c).ok());

    let spec = WebviewSessionSpec {
        log_scope: "netease-auth",
        label: NETEASE_LOGIN_LABEL,
        title: "Sign in to NetEase Cloud Music",
        profile_dir_name: NETEASE_PROFILE_DIR,
        clear_marker_name: NETEASE_CLEAR_MARKER,
        start_url: NETEASE_LOGIN_URL,
        alternate_clear_url: None,
        fallback_cookie_url: "https://music.163.com/",
        width: 960.0,
        height: 720.0,
        poll_interval_ms: 600,
        trigger_hosts: &["163.com"],
        cookie_domains_to_clear: &["163.com", "music.163.com"],
        clear_profile_before_login: true,
        additional_browser_args_windows: None,
    };

    let Some(music_u) = run_webview_cookie_session(
        app,
        &state.user_data_dir,
        &state.netease_auth,
        spec,
        previous_cookie,
        extract_netease_music_u_cookie,
    )
    .await?
    else {
        return Ok((false, state.effective_settings()));
    };

    logging::info("netease-auth", "Captured NetEase MUSIC_U cookie (value redacted)");
    state
        .secrets_store
        .set_secret(SecretKeyName::NeteaseCookie, &music_u)
        .map_err(|e| format!("{e}"))?;
    state.search_cache.invalidate_providers(&[ProviderId::Netease]);
    Ok((true, state.effective_settings()))
}
