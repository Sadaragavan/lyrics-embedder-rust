use std::collections::HashMap;
use std::sync::OnceLock;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use regex::Regex;
use sha2::{Digest, Sha256};
use tokio::sync::RwLock;
use url::Url;

use crate::logging;
use crate::providers::http_client::ProviderHttpClient;

pub const MXM_WEB_ORIGIN: &str = "https://www.musixmatch.com";
pub const MXM_BROWSER_USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
pub const DEFAULT_MXM_APP_VERSION: &str = "1.43.4";
pub const MXM_SIGNING_KEY_TTL: Duration = Duration::from_secs(6 * 3600);

#[derive(Debug, Clone)]
pub struct MxmSigningMaterial {
    pub secret_key: Vec<u8>,
    pub app_version: String,
    pub fetched_at: Instant,
}

static SIGNING_CACHE: OnceLock<RwLock<HashMap<String, MxmSigningMaterial>>> = OnceLock::new();

fn signing_cache() -> &'static RwLock<HashMap<String, MxmSigningMaterial>> {
    SIGNING_CACHE.get_or_init(|| RwLock::new(HashMap::new()))
}

#[cfg(test)]
pub async fn clear_signing_cache_for_origin(origin: &str) {
    let mut g = signing_cache().write().await;
    g.remove(origin.trim_end_matches('/'));
}

#[cfg(test)]
pub async fn seed_expired_signing_cache_for_test(
    origin: &str,
    key: &[u8],
    app_version: &str,
    age: Duration,
) {
    let mut g = signing_cache().write().await;
    let fetched_at = Instant::now().checked_sub(age).unwrap_or_else(Instant::now);
    g.insert(
        origin.trim_end_matches('/').to_string(),
        MxmSigningMaterial {
            secret_key: key.to_vec(),
            app_version: app_version.to_string(),
            fetched_at,
        },
    );
}

/// Pure-Rust RFC 2104 HMAC-SHA256 using the existing `sha2` crate (`--offline` friendly).
pub fn hmac_sha256(key: &[u8], message: &[u8]) -> [u8; 32] {
    const BLOCK_SIZE: usize = 64;
    let mut key_block = [0u8; BLOCK_SIZE];
    if key.len() > BLOCK_SIZE {
        let digest = Sha256::digest(key);
        key_block[..32].copy_from_slice(&digest);
    } else {
        key_block[..key.len()].copy_from_slice(key);
    }

    let mut ipad = [0x36u8; BLOCK_SIZE];
    let mut opad = [0x5cu8; BLOCK_SIZE];
    for i in 0..BLOCK_SIZE {
        ipad[i] ^= key_block[i];
        opad[i] ^= key_block[i];
    }

    let mut inner = Sha256::new();
    inner.update(ipad);
    inner.update(message);
    let inner_hash = inner.finalize();

    let mut outer = Sha256::new();
    outer.update(opad);
    outer.update(inner_hash);
    outer.finalize().into()
}

/// Formats UTC `YYYYMMDD` from Unix epoch seconds (Howard Hinnant's civil-from-days algorithm).
pub fn utc_yyyymmdd_from_unix_secs(unix_secs: i64) -> String {
    let days = unix_secs.div_euclid(86_400);
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + if m <= 2 { 1 } else { 0 };
    format!("{year:04}{m:02}{d:02}")
}

pub fn utc_yyyymmdd_now() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    utc_yyyymmdd_from_unix_secs(secs)
}

/// Canonicalizes query pairs matching `URL.searchParams` before appending `YYYYMMDD`, computes
/// HMAC-SHA256 Base64 signature, and appends `signature` + `signature_protocol=sha256`.
pub fn sign_musixmatch_url(
    unsigned_url: &str,
    secret_key: &[u8],
    yyyymmdd: &str,
) -> Result<String, String> {
    let mut parsed =
        Url::parse(unsigned_url).map_err(|e| format!("Invalid Musixmatch URL for signing: {e}"))?;
    let clean_pairs: Vec<(String, String)> = parsed
        .query_pairs()
        .filter(|(k, _)| k != "signature" && k != "signature_protocol")
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    if clean_pairs.is_empty() {
        parsed.set_query(None);
    } else {
        let mut qp = parsed.query_pairs_mut();
        qp.clear();
        for (k, v) in &clean_pairs {
            qp.append_pair(k, v);
        }
    }

    let to_sign = format!("{}{}", parsed.as_str(), yyyymmdd);
    let digest = hmac_sha256(secret_key, to_sign.as_bytes());
    let signature_b64 = base64::engine::general_purpose::STANDARD.encode(digest);
    parsed
        .query_pairs_mut()
        .append_pair("signature", &signature_b64)
        .append_pair("signature_protocol", "sha256");
    Ok(parsed.to_string())
}

pub fn build_mxm_headers(app_version: &str) -> [(&str, &str); 3] {
    [
        ("User-Agent", MXM_BROWSER_USER_AGENT),
        ("Referer", "https://www.musixmatch.com/"),
        ("x-mxm-app-version", app_version),
    ]
}

pub fn extract_candidate_chunk_urls(html: &str, web_origin: &str) -> Vec<String> {
    static SCRIPT_SRC_RE: OnceLock<Regex> = OnceLock::new();
    let re = SCRIPT_SRC_RE.get_or_init(|| {
        Regex::new(r#"<script[^>]+src=["']([^"']+\.js[^"']*)["']"#)
            .expect("valid script src regex")
    });

    let base = Url::parse(web_origin).ok();
    let mut app_first = Vec::new();
    let mut chunks = Vec::new();
    for cap in re.captures_iter(html) {
        let Some(raw) = cap.get(1).map(|m| m.as_str().trim()) else {
            continue;
        };
        if !raw.contains("_next/static/chunks/") && !raw.contains("_app-") {
            continue;
        }
        if raw.contains("_buildManifest")
            || raw.contains("_ssgManifest")
            || raw.contains("_clientMiddlewareManifest")
            || raw.contains("turbopack-")
        {
            continue;
        }
        let resolved = if let Some(b) = &base {
            b.join(raw).map(|u| u.to_string()).ok()
        } else {
            Some(raw.to_string())
        };
        let Some(url) = resolved else {
            continue;
        };
        if url.contains("_app") {
            app_first.push(url);
        } else {
            chunks.push(url);
        }
    }

    // Current Next.js Turbopack builds place the app config/client chunk near the end.
    chunks.reverse();
    app_first.extend(chunks);
    app_first
}

pub fn extract_signing_bundle_from_js(js: &str, chunk_url: &str) -> Option<(Vec<u8>, String)> {
    static REV_FROM_RE: OnceLock<Regex> = OnceLock::new();
    static REV_ATOB_RE: OnceLock<Regex> = OnceLock::new();
    static DIRECT_FROM_RE: OnceLock<Regex> = OnceLock::new();
    static LITERAL_KEY_RE: OnceLock<Regex> = OnceLock::new();
    static VERSION_RE: OnceLock<Regex> = OnceLock::new();
    static URL_VERSION_RE: OnceLock<Regex> = OnceLock::new();

    let rev_from_re = REV_FROM_RE.get_or_init(|| {
        Regex::new(
            r#"from\(\s*["']([A-Za-z0-9+/=]{16,})["']\s*\.split\(\s*["']{2}\s*\)\s*\.reverse\(\)\s*\.join\(\s*["']{2}\s*\)\s*,\s*["']base64["']\s*\)"#,
        )
        .expect("valid rev_from regex")
    });
    let rev_atob_re = REV_ATOB_RE.get_or_init(|| {
        Regex::new(
            r#"atob\(\s*["']([A-Za-z0-9+/=]{16,})["']\s*\.split\(\s*["']{2}\s*\)\s*\.reverse\(\)\s*\.join\(\s*["']{2}\s*\)\s*\)"#,
        )
        .expect("valid rev_atob regex")
    });
    let direct_from_re = DIRECT_FROM_RE.get_or_init(|| {
        Regex::new(r#"CLIENT_KEY\s*:\s*[a-zA-Z0-9_$.]+\.from\(\s*["']([A-Za-z0-9+/=]{16,})["']\s*,\s*["']base64["']\s*\)"#)
            .expect("valid direct_from regex")
    });
    let literal_key_re = LITERAL_KEY_RE.get_or_init(|| {
        Regex::new(r#"(?:CLIENT_KEY|APP_KEY)\s*:\s*["']([^"']{16,})["']"#)
            .expect("valid literal_key regex")
    });
    let version_re = VERSION_RE.get_or_init(|| {
        Regex::new(r#"androidVersionCode\s*:\s*["'][^"']+["'][^}]*?version\s*:\s*["']([0-9]+\.[0-9]+\.[0-9]+[^"']*)["']"#)
            .expect("valid version regex")
    });
    let url_ver_re = URL_VERSION_RE.get_or_init(|| {
        Regex::new(r#"/prod/([0-9]+\.[0-9]+\.[0-9]+[^/]*)/_next/"#)
            .expect("valid url version regex")
    });

    let mut secret_key: Option<Vec<u8>> = None;
    for re in [rev_from_re, rev_atob_re] {
        if let Some(cap) = re.captures(js) {
            let reversed: String = cap[1].chars().rev().collect();
            if let Ok(decoded) = base64::engine::general_purpose::STANDARD.decode(reversed) {
                if !decoded.is_empty() {
                    secret_key = Some(decoded);
                    break;
                }
            }
        }
    }
    if secret_key.is_none() {
        if let Some(cap) = direct_from_re.captures(js) {
            if let Ok(decoded) = base64::engine::general_purpose::STANDARD.decode(&cap[1]) {
                if !decoded.is_empty() {
                    secret_key = Some(decoded);
                }
            }
        }
    }
    if secret_key.is_none() {
        if let Some(cap) = literal_key_re.captures(js) {
            secret_key = Some(cap[1].as_bytes().to_vec());
        }
    }

    let key = secret_key?;
    let app_version = version_re
        .captures(js)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str().to_string())
        .or_else(|| {
            url_ver_re
                .captures(chunk_url)
                .and_then(|c| c.get(1))
                .map(|m| m.as_str().to_string())
        })
        .unwrap_or_else(|| DEFAULT_MXM_APP_VERSION.to_string());

    Some((key, app_version))
}

pub async fn get_signing_material(
    web_origin: &str,
    http: &ProviderHttpClient,
    force_refresh: bool,
) -> Result<MxmSigningMaterial, String> {
    let origin_key = web_origin.trim_end_matches('/').to_string();
    if !force_refresh {
        let g = signing_cache().read().await;
        if let Some(cached) = g.get(&origin_key) {
            if cached.fetched_at.elapsed() < MXM_SIGNING_KEY_TTL {
                return Ok(cached.clone());
            }
        }
    }

    let headers = build_mxm_headers(DEFAULT_MXM_APP_VERSION);
    let page_url = format!("{origin_key}/");
    let page_resp = http
        .get_bytes(&page_url, &headers, 8_000)
        .await
        .map_err(|e| format!("Failed loading Musixmatch frontend page: {}", e.message))?;
    if page_resp.status != 200 {
        return Err(format!(
            "Musixmatch frontend page returned HTTP {}.",
            page_resp.status
        ));
    }

    let html = page_resp.text_utf8();
    let chunks = extract_candidate_chunk_urls(&html, &origin_key);
    for chunk_url in chunks.into_iter().take(16) {
        let Ok(js_resp) = http.get_bytes(&chunk_url, &headers, 6_000).await else {
            continue;
        };
        if js_resp.status != 200 {
            continue;
        }
        let js_text = js_resp.text_utf8();
        if let Some((secret_key, app_version)) = extract_signing_bundle_from_js(&js_text, &chunk_url)
        {
            let mat = MxmSigningMaterial {
                secret_key,
                app_version: app_version.clone(),
                fetched_at: Instant::now(),
            };
            {
                let mut g = signing_cache().write().await;
                g.insert(origin_key, mat.clone());
            }
            logging::info(
                "mxm-sign",
                &format!(
                    "Cached Musixmatch signing bundle metadata (app_version={}, key redacted)",
                    app_version
                ),
            );
            return Ok(mat);
        }
    }

    Err("Could not locate Musixmatch signing key in frontend script chunks.".to_string())
}
