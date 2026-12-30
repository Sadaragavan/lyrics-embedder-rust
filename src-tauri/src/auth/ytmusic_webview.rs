use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use tauri::AppHandle;
use url::Url;

use crate::logging;
use crate::state::AppState;
use crate::types::{AppSettings, ProviderId, SecretKeyName};

use super::webview_session::{
    build_isolated_webview_window, clear_isolated_webview_profile, profile_dir,
    profile_identifier, run_webview_cookie_session, IsolatedWindowConfig, WebviewSessionSpec,
};
pub use super::webview_session::CookiePair;

const YTM_LOGIN_LABEL: &str = "ytm-login";
const YTM_PROFILE_DIR: &str = "ytm-webview";
const YTM_CLEAR_MARKER: &str = ".ytm-clear-pending";
const YTM_SERVICE_LOGIN_URL: &str =
    "https://accounts.google.com/ServiceLogin?service=youtube&continue=https%3A%2F%2Fmusic.youtube.com%2F";
const YTM_ADD_ACCOUNT_URL: &str =
    "https://accounts.google.com/AddSession?service=youtube&continue=https%3A%2F%2Fmusic.youtube.com%2F";
const YTM_WIN_ARGS: &str =
    "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection,DeviceBoundSessions,EnableBoundSessionCredentials";

pub fn ytm_webview_data_dir(user_data_dir: &Path) -> PathBuf {
    profile_dir(user_data_dir, YTM_PROFILE_DIR)
}

pub fn extract_authenticated_ytm_cookie_header(cookies: &[CookiePair]) -> Option<String> {
    let mut relevant: Vec<&CookiePair> = cookies
        .iter()
        .filter(|c| {
            let d = c.domain.to_ascii_lowercase();
            d == "music.youtube.com" || d == ".youtube.com" || d == "youtube.com"
        })
        .collect();

    // Apply broader .youtube.com/youtube.com cookies first so host-specific music.youtube.com wins collisions.
    relevant.sort_by_key(|c| c.domain.eq_ignore_ascii_case("music.youtube.com"));

    let mut by_name: HashMap<&str, &str> = HashMap::new();
    for c in relevant {
        if !c.name.is_empty() && !c.value.is_empty() {
            by_name.insert(c.name.as_str(), c.value.as_str());
        }
    }

    let has_sapisid = ["SAPISID", "__Secure-3PAPISID", "__Secure-1PAPISID"]
        .iter()
        .any(|k| by_name.contains_key(k));
    let has_session = [
        "SID",
        "HSID",
        "SSID",
        "__Secure-3PSID",
        "__Secure-1PSID",
        "LOGIN_INFO",
    ]
    .iter()
    .any(|k| by_name.contains_key(k));

    if !has_sapisid || !has_session {
        return None;
    }

    let mut pairs: Vec<String> = by_name
        .into_iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect();
    pairs.sort();
    Some(pairs.join("; "))
}

pub async fn mark_and_clear_ytm_webview(app: &AppHandle, user_data_dir: &Path) {
    clear_isolated_webview_profile(
        app,
        user_data_dir,
        YTM_LOGIN_LABEL,
        YTM_PROFILE_DIR,
        YTM_CLEAR_MARKER,
    )
    .await;
}

/// Smoke helper verifying that the isolated system-webview sign-in window opens cleanly alongside `main`.
pub async fn verify_ytm_login_webview_creation(app: &AppHandle, user_data_dir: &Path) -> Result<(), String> {
    let ytm_dir = ytm_webview_data_dir(user_data_dir);
    std::fs::create_dir_all(&ytm_dir).map_err(|e| format!("create_dir_all failed: {e}"))?;
    let blank = Url::parse("about:blank").map_err(|e| format!("{e}"))?;
    let (tx, rx) = tokio::sync::oneshot::channel::<Result<(), String>>();
    let app2 = app.clone();
    app.run_on_main_thread(move || {
        let res = build_isolated_webview_window(
            &app2,
            IsolatedWindowConfig {
                log_scope: "ytm-auth",
                label: YTM_LOGIN_LABEL,
                title: "Sign in to YouTube Music",
                profile_path: &ytm_dir,
                profile_id: profile_identifier(YTM_PROFILE_DIR),
                url: blank,
                width: 480.0,
                height: 720.0,
                visible: false,
                additional_browser_args_windows: Some(YTM_WIN_ARGS),
            },
            |_, _| {},
        )
        .and_then(|win| {
            let _ = win.cookies().map_err(|e| format!("cookies read failed: {e}"))?;
            let _ = win.destroy();
            Ok(())
        });
        let _ = tx.send(res);
    })
    .map_err(|e| format!("run_on_main_thread failed: {e}"))?;
    rx.await
        .map_err(|_| "Sign-in webview verification channel closed".to_string())?
}

/// Opens a native system-webview sign-in window (`accounts.google.com` -> `music.youtube.com`)
/// in its own isolated profile without remote debugging or User-Agent spoofing, reading
/// authenticated `.youtube.com` cookies on the UI thread upon landing on `music.youtube.com`.
pub async fn sign_in_via_webview(app: &AppHandle, state: &Arc<AppState>) -> Result<(bool, AppSettings), String> {
    let previous_cookies = state.secrets_store.get_resolved().yt_music_cookies;
    let spec = WebviewSessionSpec {
        log_scope: "ytm-auth",
        label: YTM_LOGIN_LABEL,
        title: "Sign in to YouTube Music",
        profile_dir_name: YTM_PROFILE_DIR,
        clear_marker_name: YTM_CLEAR_MARKER,
        start_url: YTM_SERVICE_LOGIN_URL,
        alternate_clear_url: Some(YTM_ADD_ACCOUNT_URL),
        fallback_cookie_url: "https://music.youtube.com/",
        width: 480.0,
        height: 720.0,
        poll_interval_ms: 600,
        trigger_hosts: &["music.youtube.com"],
        cookie_domains_to_clear: &["google.com", "youtube.com"],
        clear_profile_before_login: previous_cookies.is_some(),
        additional_browser_args_windows: Some(YTM_WIN_ARGS),
    };

    let Some(cookie_header) = run_webview_cookie_session(
        app,
        &state.user_data_dir,
        &state.ytm_auth,
        spec,
        previous_cookies,
        extract_authenticated_ytm_cookie_header,
    )
    .await?
    else {
        return Ok((false, state.effective_settings()));
    };

    logging::info("ytm-auth", "Captured authenticated YTM cookies (values redacted)");
    state
        .secrets_store
        .set_secret(SecretKeyName::YtMusicCookies, &cookie_header)
        .map_err(|e| format!("{e}"))?;
    let mut settings = state.settings_store.load();
    settings.has_yt_music_cookies = true;
    settings.yt_music_show_sign_in_prompt = false;
    state
        .settings_store
        .save(settings)
        .map_err(|e| format!("{e}"))?;
    state.search_cache.invalidate_providers(&[
        ProviderId::YtmusicSearch,
        ProviderId::YtmusicLyrics,
        ProviderId::Limusic,
        ProviderId::Unison,
    ]);
    Ok((true, state.effective_settings()))
}
