use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::types::{SecretKeyName, SecretsStatus};

use super::atomic_fs::atomic_write_bytes;
use super::dpapi::DpapiAdapter;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedSecrets {
    pub musixmatch_token: Option<String>,
    #[serde(default)]
    pub musixmatch_app_id: Option<String>,
    pub boidu_api_key: Option<String>,
    pub netease_cookie: Option<String>,
    pub ai_api_key: Option<String>,
    pub yt_music_cookies: Option<String>,
}

pub struct SecretsStore {
    file_path: PathBuf,
    dpapi: Arc<dyn DpapiAdapter>,
}

impl SecretsStore {
    pub fn new(user_data_dir: &Path, dpapi: Arc<dyn DpapiAdapter>) -> Self {
        Self {
            file_path: user_data_dir.join("secrets.enc.bin"),
            dpapi,
        }
    }

    pub fn get_resolved(&self) -> ResolvedSecrets {
        let Ok(enc) = std::fs::read(&self.file_path) else {
            return ResolvedSecrets::default();
        };
        let Ok(plain) = self.dpapi.unprotect(&enc) else {
            return ResolvedSecrets::default();
        };
        serde_json::from_slice(&plain).unwrap_or_default()
    }

    pub fn get_status(&self) -> SecretsStatus {
        let s = self.get_resolved();
        SecretsStatus {
            has_musixmatch_token: s.musixmatch_token.as_deref().is_some_and(|v| !v.is_empty()),
            has_boidu_api_key: s.boidu_api_key.as_deref().is_some_and(|v| !v.is_empty()),
            has_netease_cookie: s.netease_cookie.as_deref().is_some_and(|v| !v.is_empty()),
            has_ai_api_key: s.ai_api_key.as_deref().is_some_and(|v| !v.is_empty()),
            has_yt_music_cookies: s.yt_music_cookies.as_deref().is_some_and(|v| !v.is_empty()),
        }
    }

    pub fn set_musixmatch_session(&self, token: &str, app_id: &str) -> anyhow::Result<SecretsStatus> {
        let mut s = self.get_resolved();
        let trimmed_tok = token.trim().to_string();
        if trimmed_tok.is_empty() {
            s.musixmatch_token = None;
            s.musixmatch_app_id = None;
        } else {
            let trimmed_app = app_id.trim();
            s.musixmatch_token = Some(trimmed_tok);
            s.musixmatch_app_id = Some(if trimmed_app.is_empty() {
                "mxm-com-v1.0".to_string()
            } else {
                trimmed_app.to_string()
            });
        }
        self.write_secrets(&s)?;
        Ok(self.get_status())
    }

    pub fn set_secret(&self, key: SecretKeyName, value: &str) -> anyhow::Result<SecretsStatus> {
        let mut s = self.get_resolved();
        let trimmed = value.trim().to_string();
        let opt = if trimmed.is_empty() { None } else { Some(trimmed) };
        match key {
            SecretKeyName::MusixmatchToken => {
                s.musixmatch_token = opt;
                if s.musixmatch_token.is_none() {
                    s.musixmatch_app_id = None;
                } else if s.musixmatch_app_id.is_none() {
                    s.musixmatch_app_id = Some("mxm-com-v1.0".to_string());
                }
            }
            SecretKeyName::BoiduApiKey => s.boidu_api_key = opt,
            SecretKeyName::NeteaseCookie => s.netease_cookie = opt,
            SecretKeyName::AiApiKey => s.ai_api_key = opt,
            SecretKeyName::YtMusicCookies => s.yt_music_cookies = opt,
        }
        self.write_secrets(&s)?;
        Ok(self.get_status())
    }

    pub fn delete_secret(&self, key: SecretKeyName) -> anyhow::Result<SecretsStatus> {
        let mut s = self.get_resolved();
        match key {
            SecretKeyName::MusixmatchToken => {
                s.musixmatch_token = None;
                s.musixmatch_app_id = None;
            }
            SecretKeyName::BoiduApiKey => s.boidu_api_key = None,
            SecretKeyName::NeteaseCookie => s.netease_cookie = None,
            SecretKeyName::AiApiKey => s.ai_api_key = None,
            SecretKeyName::YtMusicCookies => s.yt_music_cookies = None,
        }
        self.write_secrets(&s)?;
        Ok(self.get_status())
    }

    fn write_secrets(&self, secrets: &ResolvedSecrets) -> anyhow::Result<()> {
        let plain = serde_json::to_vec(secrets)?;
        let enc = self.dpapi.protect(&plain)?;
        atomic_write_bytes(&self.file_path, &enc)?;
        Ok(())
    }
}
