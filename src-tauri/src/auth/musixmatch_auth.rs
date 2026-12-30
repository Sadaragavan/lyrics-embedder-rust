use std::path::Path;
use std::sync::{Arc, OnceLock};

use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::AppHandle;

use crate::logging;
use crate::state::AppState;
use crate::types::{AppSettings, ProviderId};

use super::webview_session::{
    clear_isolated_webview_profile, run_webview_cookie_session, CookiePair, WebviewSessionSpec,
};

pub const DEFAULT_MXM_APP_ID: &str = "mxm-com-v1.0";
pub const FALLBACK_MXM_APP_ID: &str = "web-desktop-app-v1.0";

const MXM_LOGIN_LABEL: &str = "mxm-login";
const MXM_PROFILE_DIR: &str = "mxm-webview";
const MXM_CLEAR_MARKER: &str = ".mxm-clear-pending";
const MXM_LOGIN_URL: &str = "https://www.musixmatch.com/";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MxmSessionToken {
    pub token: String,
    pub app_id: String,
}

fn is_ignored_app_id(app_id: &str) -> bool {
    let lower = app_id.trim().to_ascii_lowercase();
    lower.contains("-dev") || lower.contains("-pp")
}

fn looks_like_app_id(key: &str) -> bool {
    let lower = key.trim().to_ascii_lowercase();
    lower.starts_with("mxm-com")
        || lower.starts_with("web-desktop-app")
        || (lower.contains("-app-") && lower.contains("-v"))
}

fn app_id_priority(app_id: &str) -> u8 {
    let lower = app_id.trim().to_ascii_lowercase();
    if lower == DEFAULT_MXM_APP_ID {
        3
    } else if lower == FALLBACK_MXM_APP_ID {
        2
    } else {
        1
    }
}

/// Validates a Musixmatch usertoken, rejecting empty values, strings under 16 chars,
/// whitespace/control characters, JSON wrappers, `"UpgradeOnly"`, and dummy all-zero strings.
pub fn is_valid_musixmatch_user_token(raw: &str) -> bool {
    if raw.is_empty()
        || raw.len() < 16
        || raw.chars().any(|c| c.is_whitespace() || c.is_control())
        || raw.starts_with('{')
        || raw.starts_with('[')
        || raw.contains('"')
        || raw.contains("UpgradeOnly")
    {
        return false;
    }
    !raw.chars().all(|c| c == '0' || c == '-')
}

fn push_if_valid(
    out: &mut Vec<MxmSessionToken>,
    token: &str,
    app_id: &str,
) {
    let tok = token.trim();
    let app = app_id.trim();
    if tok.is_empty() || app.is_empty() || is_ignored_app_id(app) {
        return;
    }
    if is_valid_musixmatch_user_token(tok) {
        out.push(MxmSessionToken {
            token: tok.to_string(),
            app_id: app.to_string(),
        });
    }
}

fn select_best_entry(entries: Vec<MxmSessionToken>) -> Option<MxmSessionToken> {
    let mut best: Option<MxmSessionToken> = None;
    let mut best_prio = 0u8;
    for entry in entries {
        if is_ignored_app_id(&entry.app_id) || !is_valid_musixmatch_user_token(&entry.token) {
            continue;
        }
        let prio = app_id_priority(&entry.app_id);
        if best.is_none() || prio > best_prio {
            best_prio = prio;
            best = Some(entry);
        }
    }
    best
}

fn decode_url_layers(raw: &str) -> Vec<String> {
    let trimmed = raw.trim();
    let mut layers = vec![trimmed.to_string()];
    if let Ok(once) = urlencoding::decode(trimmed) {
        let once_s = once.trim().to_string();
        if once_s != trimmed {
            layers.push(once_s.clone());
            if let Ok(twice) = urlencoding::decode(&once_s) {
                let twice_s = twice.trim().to_string();
                if twice_s != once_s {
                    layers.push(twice_s);
                }
            }
        }
    }
    layers
}

fn collect_entries_from_json(
    val: &Value,
    hint_app_id: Option<&str>,
    out: &mut Vec<MxmSessionToken>,
) {
    match val {
        Value::String(s) => {
            let trimmed = s.trim();
            if trimmed.starts_with('{') || trimmed.starts_with('[') {
                if let Ok(nested) = serde_json::from_str::<Value>(trimmed) {
                    collect_entries_from_json(&nested, hint_app_id, out);
                    return;
                }
            }
            if let Some(app) = hint_app_id {
                push_if_valid(out, trimmed, app);
            }
        }
        Value::Array(arr) => {
            for item in arr {
                collect_entries_from_json(item, hint_app_id, out);
            }
        }
        Value::Object(map) => {
            let entry_app = ["app_id", "appId", "client_id", "clientId", "id", "name"]
                .iter()
                .find_map(|k| map.get(*k).and_then(|v| v.as_str()))
                .map(str::trim);

            if let Some(app) = entry_app {
                if is_ignored_app_id(app) {
                    return;
                }
            }

            let effective_app = entry_app.or(hint_app_id);
            for tok_key in ["user_token", "usertoken", "value", "token"] {
                if let Some(tok) = map.get(tok_key).and_then(|v| v.as_str()) {
                    push_if_valid(out, tok, effective_app.unwrap_or(DEFAULT_MXM_APP_ID));
                }
            }

            for (k, v) in map {
                if is_ignored_app_id(k) {
                    continue;
                }
                if ["user_token", "usertoken", "value", "token"].contains(&k.as_str())
                    && v.is_string()
                {
                    continue;
                }
                if looks_like_app_id(k) {
                    collect_entries_from_json(v, Some(k.as_str()), out);
                } else {
                    collect_entries_from_json(v, effective_app, out);
                }
            }
        }
        _ => {}
    }
}

fn collect_entries_from_payload(
    raw: &str,
    default_app_id: Option<&str>,
    out: &mut Vec<MxmSessionToken>,
) {
    let layers = decode_url_layers(raw);
    for candidate in &layers {
        let trimmed = candidate.trim();
        if trimmed.starts_with('{') || trimmed.starts_with('[') {
            if let Ok(val) = serde_json::from_str::<Value>(trimmed) {
                collect_entries_from_json(&val, default_app_id, out);
                return;
            }
        }
    }
    for candidate in &layers {
        let trimmed = candidate.trim();
        let fallback_app = default_app_id.unwrap_or(DEFAULT_MXM_APP_ID);
        if is_valid_musixmatch_user_token(trimmed) {
            push_if_valid(out, trimmed, fallback_app);
            return;
        }
    }
}

pub fn extract_musixmatch_session_from_cookies(cookies: &[CookiePair]) -> Option<MxmSessionToken> {
    let mut candidates = Vec::new();
    for c in cookies {
        let domain = c.domain.trim_start_matches('.').to_ascii_lowercase();
        let is_mxm = domain == "musixmatch.com" || domain.ends_with(".musixmatch.com");
        if !is_mxm {
            continue;
        }
        let name = c.name.trim();
        if is_ignored_app_id(name) {
            continue;
        }
        let name_matches = name.eq_ignore_ascii_case("musixmatchUserToken")
            || name.eq_ignore_ascii_case("usertoken")
            || name.eq_ignore_ascii_case("user_token")
            || name.contains("mxm-com")
            || name.contains("web-desktop-app");
        if !name_matches {
            continue;
        }
        let hint = if looks_like_app_id(name) {
            Some(name)
        } else {
            None
        };
        collect_entries_from_payload(&c.value, hint, &mut candidates);
    }
    select_best_entry(candidates)
}

pub fn extract_musixmatch_token_from_cookies(cookies: &[CookiePair]) -> Option<String> {
    extract_musixmatch_session_from_cookies(cookies).map(|s| s.token)
}

fn collect_from_next_data_tree(val: &Value, out: &mut Vec<MxmSessionToken>) {
    match val {
        Value::Array(arr) => {
            for item in arr {
                collect_from_next_data_tree(item, out);
            }
        }
        Value::Object(map) => {
            for (k, v) in map {
                let lower = k.to_ascii_lowercase();
                if is_ignored_app_id(k) {
                    continue;
                }
                let is_token_container = lower == "musixmatchusertoken"
                    || lower == "usertokens"
                    || lower == "usertoken"
                    || lower == "user_token"
                    || looks_like_app_id(k);
                if is_token_container {
                    if let Some(s) = v.as_str() {
                        let hint = if looks_like_app_id(k) {
                            Some(k.as_str())
                        } else {
                            None
                        };
                        collect_entries_from_payload(s, hint, out);
                    } else {
                        let hint = if looks_like_app_id(k) {
                            Some(k.as_str())
                        } else {
                            None
                        };
                        collect_entries_from_json(v, hint, out);
                    }
                } else {
                    collect_from_next_data_tree(v, out);
                }
            }
        }
        _ => {}
    }
}

pub fn extract_musixmatch_session_from_html(html: &str) -> Option<MxmSessionToken> {
    static NEXT_DATA_RE: OnceLock<Regex> = OnceLock::new();
    static INLINE_COOKIE_RE: OnceLock<Regex> = OnceLock::new();

    let next_re = NEXT_DATA_RE.get_or_init(|| {
        Regex::new(r#"(?is)<script[^>]*id=["']__NEXT_DATA__["'][^>]*>([\s\S]*?)</script>"#)
            .expect("valid __NEXT_DATA__ regex")
    });
    let inline_re = INLINE_COOKIE_RE.get_or_init(|| {
        Regex::new(r#"(?i)(?:"musixmatchUserToken"|musixmatchUserToken)\s*[:=]\s*("(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'|\{[\s\S]{16,4096}?\})"#)
            .expect("valid inline token regex")
    });

    let mut candidates = Vec::new();
    for cap in next_re.captures_iter(html) {
        if let Some(body) = cap.get(1) {
            if let Ok(val) = serde_json::from_str::<Value>(body.as_str().trim()) {
                collect_from_next_data_tree(&val, &mut candidates);
            }
        }
    }

    for cap in inline_re.captures_iter(html) {
        if let Some(raw_m) = cap.get(1) {
            let snippet = raw_m.as_str().trim();
            if snippet.starts_with('"') && snippet.ends_with('"') {
                if let Ok(unquoted) = serde_json::from_str::<String>(snippet) {
                    collect_entries_from_payload(&unquoted, None, &mut candidates);
                    continue;
                }
            } else if snippet.starts_with('\'') && snippet.ends_with('\'') && snippet.len() >= 2 {
                let inner = &snippet[1..snippet.len() - 1];
                collect_entries_from_payload(inner, None, &mut candidates);
                continue;
            }
            collect_entries_from_payload(snippet, None, &mut candidates);
        }
    }

    select_best_entry(candidates)
}

/// Parses manually pasted Musixmatch credentials from Settings: supports raw network tokens
/// (defaulting `app_id` to `mxm-com-v1.0`), `musixmatchUserToken=...` cookie snippets, and
/// full URL-encoded or decoded `musixmatchUserToken` JSON payloads.
pub fn parse_musixmatch_manual_input(raw: &str) -> Result<MxmSessionToken, String> {
    if raw.chars().any(|c| c == '\r' || c == '\n') {
        return Err("Invalid Musixmatch usertoken: must not contain CR/LF line breaks.".to_string());
    }
    let mut trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Musixmatch usertoken cannot be empty.".to_string());
    }
    if let Some(rest) = trimmed
        .strip_prefix("Cookie:")
        .or_else(|| trimmed.strip_prefix("cookie:"))
    {
        trimmed = rest.trim();
    }

    let mut candidates = Vec::new();
    if trimmed.contains('=') && !trimmed.starts_with('{') && !trimmed.starts_with('[') {
        for part in trimmed.split(';') {
            let kv = part.trim();
            if let Some((k, v)) = kv.split_once('=') {
                let key = k.trim();
                if is_ignored_app_id(key) {
                    continue;
                }
                if key.eq_ignore_ascii_case("musixmatchUserToken")
                    || key.eq_ignore_ascii_case("usertoken")
                    || key.eq_ignore_ascii_case("user_token")
                    || key.contains("mxm-com")
                    || key.contains("web-desktop-app")
                {
                    let hint = if looks_like_app_id(key) {
                        Some(key)
                    } else {
                        None
                    };
                    collect_entries_from_payload(v.trim(), hint, &mut candidates);
                }
            }
        }
    }

    if candidates.is_empty() {
        collect_entries_from_payload(trimmed, Some(DEFAULT_MXM_APP_ID), &mut candidates);
    }

    select_best_entry(candidates).ok_or_else(|| {
        "Invalid Musixmatch usertoken: provide a valid non-dev/non-pp token (>= 16 chars) or musixmatchUserToken cookie value."
            .to_string()
    })
}

pub async fn clear_musixmatch_webview_profile(app: &AppHandle, user_data_dir: &Path) {
    clear_isolated_webview_profile(
        app,
        user_data_dir,
        MXM_LOGIN_LABEL,
        MXM_PROFILE_DIR,
        MXM_CLEAR_MARKER,
    )
    .await;
}

/// Deprecated: anonymous `apic-desktop.musixmatch.com/ws/1.1/token.get` only returns all-zero
/// dummy tokens or triggers poison responses and is no longer called.
pub async fn fetch_and_save_musixmatch_token(
    state: &Arc<AppState>,
) -> (bool, AppSettings, Option<String>) {
    let msg = "Anonymous desktop token fetch is deprecated/unsupported by Musixmatch (returns dummy tokens). Use Browser Sign-In or paste musixmatchUserToken from www.musixmatch.com.".to_string();
    logging::warn("mxm-auth", &msg);
    (false, state.effective_settings(), Some(msg))
}

pub async fn sign_in_musixmatch_via_webview(
    app: &AppHandle,
    state: &Arc<AppState>,
) -> Result<(bool, AppSettings), String> {
    let resolved = state.secrets_store.get_resolved();
    let prev_session_json = resolved.musixmatch_token.map(|tok| {
        let app_id = resolved
            .musixmatch_app_id
            .unwrap_or_else(|| DEFAULT_MXM_APP_ID.to_string());
        serde_json::to_string(&MxmSessionToken { token: tok, app_id }).unwrap_or_default()
    });
    let spec = WebviewSessionSpec {
        log_scope: "mxm-auth",
        label: MXM_LOGIN_LABEL,
        title: "Sign in to Musixmatch",
        profile_dir_name: MXM_PROFILE_DIR,
        clear_marker_name: MXM_CLEAR_MARKER,
        start_url: MXM_LOGIN_URL,
        alternate_clear_url: None,
        fallback_cookie_url: MXM_LOGIN_URL,
        width: 800.0,
        height: 720.0,
        poll_interval_ms: 600,
        trigger_hosts: &["musixmatch.com"],
        cookie_domains_to_clear: &["musixmatch.com"],
        clear_profile_before_login: true,
        additional_browser_args_windows: None,
    };

    let Some(serialized) = run_webview_cookie_session(
        app,
        &state.user_data_dir,
        &state.mxm_auth,
        spec,
        prev_session_json,
        |cookies| {
            extract_musixmatch_session_from_cookies(cookies)
                .and_then(|sess| serde_json::to_string(&sess).ok())
        },
    )
    .await?
    else {
        return Ok((false, state.effective_settings()));
    };

    let session: MxmSessionToken = serde_json::from_str(&serialized)
        .map_err(|e| format!("Failed parsing captured Musixmatch session: {e}"))?;
    logging::info(
        "mxm-auth",
        &format!(
            "Captured Musixmatch usertoken via system webview (app_id={}, value redacted)",
            session.app_id
        ),
    );
    state
        .secrets_store
        .set_musixmatch_session(&session.token, &session.app_id)
        .map_err(|e| format!("{e}"))?;
    state
        .search_cache
        .invalidate_providers(&[ProviderId::Musixmatch]);
    Ok((true, state.effective_settings()))
}
