use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use sha2::{Digest, Sha256};
use tauri::webview::{NewWindowResponse, PageLoadEvent};
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder};
use tokio::sync::{oneshot, watch, Mutex as AsyncMutex};
use url::Url;

use crate::logging;

#[derive(Debug, Clone)]
pub struct CookiePair {
    pub name: String,
    pub value: String,
    pub domain: String,
}

pub struct ActiveWebviewAuth {
    pub cancel_tx: oneshot::Sender<()>,
    pub done_rx: watch::Receiver<bool>,
}

pub struct WebviewSessionSpec {
    pub log_scope: &'static str,
    pub label: &'static str,
    pub title: &'static str,
    pub profile_dir_name: &'static str,
    pub clear_marker_name: &'static str,
    pub start_url: &'static str,
    pub alternate_clear_url: Option<&'static str>,
    pub fallback_cookie_url: &'static str,
    pub width: f64,
    pub height: f64,
    pub poll_interval_ms: u64,
    pub trigger_hosts: &'static [&'static str],
    pub cookie_domains_to_clear: &'static [&'static str],
    pub clear_profile_before_login: bool,
    pub additional_browser_args_windows: Option<&'static str>,
}

pub fn profile_dir(user_data_dir: &Path, profile_dir_name: &str) -> PathBuf {
    user_data_dir.join(profile_dir_name)
}

/// Stable 16-byte webview profile identifier used where `data_directory` is unsupported (macOS WKWebView).
pub fn profile_identifier(profile_dir_name: &str) -> [u8; 16] {
    let mut hasher = Sha256::new();
    hasher.update(b"lyrics-embedder-4-webview-profile:");
    hasher.update(profile_dir_name.as_bytes());
    let digest = hasher.finalize();
    let mut id = [0u8; 16];
    id.copy_from_slice(&digest[..16]);
    id
}

#[cfg(any(target_os = "macos", test))]
pub(crate) fn parse_macos_major_version(version: &str) -> Option<u32> {
    version.trim().split('.').next()?.parse::<u32>().ok()
}

#[cfg(target_os = "macos")]
fn macos_profile_isolation_supported() -> bool {
    let Ok(output) = std::process::Command::new("/usr/bin/sw_vers")
        .arg("-productVersion")
        .output()
    else {
        return false;
    };
    if !output.status.success() {
        return false;
    }
    let Ok(version) = String::from_utf8(output.stdout) else {
        return false;
    };
    parse_macos_major_version(&version).is_some_and(|major| major >= 14)
}

pub async fn destroy_webview_window(app: &AppHandle, label: &str) {
    let (tx, rx) = oneshot::channel::<()>();
    let app2 = app.clone();
    let label_owned = label.to_string();
    if app
        .run_on_main_thread(move || {
            if let Some(w) = app2.get_webview_window(&label_owned) {
                let _ = w.destroy();
            }
            let _ = tx.send(());
        })
        .is_ok()
    {
        let _ = rx.await;
    }
}

pub async fn clear_isolated_webview_profile(
    app: &AppHandle,
    user_data_dir: &Path,
    label: &str,
    profile_dir_name: &str,
    clear_marker_name: &str,
) {
    destroy_webview_window(app, label).await;
    let dir = profile_dir(user_data_dir, profile_dir_name);
    let marker = user_data_dir.join(clear_marker_name);
    // On macOS below 14 WKWebView ignores profile identifiers, so the data store
    // cannot be removed and the next sign-in falls back to clearing cookies.
    #[cfg(target_os = "macos")]
    let mut cleared = macos_profile_isolation_supported()
        && app
            .remove_profile(profile_identifier(profile_dir_name))
            .await
            .is_ok();
    #[cfg(not(target_os = "macos"))]
    let mut cleared = true;
    if dir.exists() && std::fs::remove_dir_all(&dir).is_err() {
        cleared = false;
    }
    if cleared {
        let _ = std::fs::remove_file(&marker);
    } else {
        let _ = std::fs::write(&marker, b"1");
    }
}

pub async fn cancel_active_session(slot: &AsyncMutex<Option<ActiveWebviewAuth>>) {
    let prev = { slot.lock().await.take() };
    if let Some(mut handle) = prev {
        let _ = handle.cancel_tx.send(());
        let _ = tokio::time::timeout(
            Duration::from_millis(1200),
            handle.done_rx.wait_for(|&done| done),
        )
        .await;
    }
}

fn domain_matches_any(domain: &str, targets: &[&str]) -> bool {
    let bare = domain.trim_start_matches('.').to_ascii_lowercase();
    if bare.is_empty() {
        return false;
    }
    targets.iter().any(|t| {
        let pat = t.trim_start_matches('.').to_ascii_lowercase();
        bare == pat || bare.ends_with(&format!(".{pat}"))
    })
}

fn clear_domain_cookies_sync(win: &WebviewWindow, domains: &[&str]) {
    let Ok(cookies) = win.cookies() else {
        return;
    };
    for cookie in cookies {
        let dom = cookie.domain().unwrap_or_default();
        if domain_matches_any(dom, domains) {
            let _ = win.delete_cookie(cookie);
        }
    }
}

/// Permits only HTTPS popup windows (such as OAuth login flows) inside isolated sign-in webviews.
pub fn should_allow_popup_url(url: &Url) -> bool {
    url.scheme().eq_ignore_ascii_case("https")
}

pub struct IsolatedWindowConfig<'a> {
    pub log_scope: &'a str,
    pub label: &'a str,
    pub title: &'a str,
    pub profile_path: &'a Path,
    pub profile_id: [u8; 16],
    pub url: Url,
    pub width: f64,
    pub height: f64,
    pub visible: bool,
    pub additional_browser_args_windows: Option<&'a str>,
}

pub fn build_isolated_webview_window<F>(
    app: &AppHandle,
    cfg: IsolatedWindowConfig<'_>,
    on_load: F,
) -> Result<WebviewWindow, String>
where
    F: Fn(WebviewWindow, tauri::webview::PageLoadPayload<'_>) + Send + Sync + 'static,
{
    let popup_scope = cfg.log_scope.to_string();
    let builder = WebviewWindowBuilder::new(app, cfg.label, WebviewUrl::External(cfg.url))
        .title(cfg.title)
        .inner_size(cfg.width, cfg.height)
        .resizable(true)
        .center()
        .visible(cfg.visible)
        .on_new_window(move |url, _features| {
            let scheme = url.scheme();
            let host = url.host_str().unwrap_or("-");
            if should_allow_popup_url(&url) {
                logging::info(
                    &popup_scope,
                    &format!("Allowed popup window scheme={scheme} host={host}"),
                );
                NewWindowResponse::Allow
            } else {
                logging::info(
                    &popup_scope,
                    &format!("Denied non-HTTPS popup window scheme={scheme} host={host}"),
                );
                NewWindowResponse::Deny
            }
        })
        .on_page_load(on_load);

    // WKWebView does not support custom data directories, so macOS 14+ uses a
    // stable WKWebsiteDataStore profile identifier instead (older releases fall
    // back to the default store and cookie clearing).
    #[cfg(target_os = "macos")]
    let builder = {
        let _ = cfg.profile_path;
        if macos_profile_isolation_supported() {
            builder.profile_identifier(cfg.profile_id)
        } else {
            let _ = cfg.profile_id;
            builder
        }
    };
    #[cfg(not(target_os = "macos"))]
    let builder = {
        let _ = cfg.profile_id;
        builder.data_directory(cfg.profile_path.to_path_buf())
    };

    #[cfg(target_os = "windows")]
    let builder = if let Some(args) = cfg.additional_browser_args_windows {
        builder.additional_browser_args(args)
    } else {
        builder
    };
    #[cfg(not(target_os = "windows"))]
    let builder = {
        let _ = cfg.additional_browser_args_windows;
        builder
    };

    builder
        .build()
        .map_err(|e| format!("Failed creating sign-in webview window: {e}"))
}

async fn read_cookies_via_main_thread<E>(
    app: &AppHandle,
    label: &str,
    fallback_cookie_url: &str,
    extractor: &Arc<E>,
) -> Option<String>
where
    E: Fn(&[CookiePair]) -> Option<String> + Send + Sync + 'static,
{
    let (tx, rx) = oneshot::channel::<Option<String>>();
    let app2 = app.clone();
    let label_owned = label.to_string();
    let fallback_url = fallback_cookie_url.to_string();
    let ext = Arc::clone(extractor);

    if app
        .run_on_main_thread(move || {
            let found = app2.get_webview_window(&label_owned).and_then(|w| {
                let raw_cookies = w.cookies().ok().or_else(|| {
                    Url::parse(&fallback_url)
                        .ok()
                        .and_then(|u| w.cookies_for_url(u).ok())
                })?;
                let pairs: Vec<CookiePair> = raw_cookies
                    .into_iter()
                    .map(|c| CookiePair {
                        name: c.name().to_string(),
                        value: c.value().to_string(),
                        domain: c.domain().unwrap_or_default().to_string(),
                    })
                    .collect();
                ext(&pairs)
            });
            let _ = tx.send(found);
        })
        .is_err()
    {
        return None;
    }
    rx.await.unwrap_or(None)
}

fn host_matches_trigger(host: &str, triggers: &[&str]) -> bool {
    let lower = host.to_ascii_lowercase();
    triggers.iter().any(|t| {
        let target = t.trim_start_matches('.').to_ascii_lowercase();
        lower == target || lower.ends_with(&format!(".{target}"))
    })
}

/// Runs a complete isolated system-webview sign-in window with duplicate-call serialization,
/// stale profile/cookie wiping, UI-thread cookie inspection, and clean cancellation.
pub async fn run_webview_cookie_session<E>(
    app: &AppHandle,
    user_data_dir: &Path,
    active_slot: &AsyncMutex<Option<ActiveWebviewAuth>>,
    spec: WebviewSessionSpec,
    ignored_previous_value: Option<String>,
    extractor: E,
) -> Result<Option<String>, String>
where
    E: Fn(&[CookiePair]) -> Option<String> + Send + Sync + 'static,
{
    cancel_active_session(active_slot).await;
    destroy_webview_window(app, spec.label).await;

    let prof_dir = profile_dir(user_data_dir, spec.profile_dir_name);
    let profile_id = profile_identifier(spec.profile_dir_name);
    let clear_marker = user_data_dir.join(spec.clear_marker_name);
    let mut needs_cookie_clear = spec.clear_profile_before_login || clear_marker.exists();
    if needs_cookie_clear {
        #[cfg(target_os = "macos")]
        let cleared = {
            let _ = std::fs::remove_dir_all(&prof_dir);
            macos_profile_isolation_supported()
                && app.remove_profile(profile_id).await.is_ok()
        };
        #[cfg(not(target_os = "macos"))]
        let cleared = !prof_dir.exists() || std::fs::remove_dir_all(&prof_dir).is_ok();
        if cleared {
            let _ = std::fs::remove_file(&clear_marker);
            needs_cookie_clear = false;
        }
    }
    std::fs::create_dir_all(&prof_dir)
        .map_err(|e| format!("Failed creating sign-in webview folder: {e}"))?;

    let start_url_str = if needs_cookie_clear {
        spec.alternate_clear_url.unwrap_or(spec.start_url)
    } else {
        spec.start_url
    };
    let start_url = Url::parse(start_url_str).map_err(|e| format!("{e}"))?;

    logging::info(
        spec.log_scope,
        &format!(
            "Opening sign-in webview (needs_cookie_clear={}, size={}x{}, dir={})",
            needs_cookie_clear,
            spec.width as i32,
            spec.height as i32,
            prof_dir.display()
        ),
    );

    let (result_tx, mut result_rx) = oneshot::channel::<Result<String, String>>();
    let (cancel_tx, mut cancel_rx) = oneshot::channel::<()>();
    let (done_tx, done_rx) = watch::channel(false);

    {
        let mut active = active_slot.lock().await;
        *active = Some(ActiveWebviewAuth { cancel_tx, done_rx });
    }

    let result_slot = Arc::new(Mutex::new(Some(result_tx)));
    let cancel_event_slot = Arc::clone(&result_slot);
    let (stop_tx, mut stop_rx) = oneshot::channel::<()>();
    let (notify_tx, mut notify_rx) = tokio::sync::mpsc::unbounded_channel::<()>();

    let extractor_arc = Arc::new(extractor);
    let app_for_poll = app.clone();
    let result_for_poll = Arc::clone(&result_slot);
    let ignored_prev = ignored_previous_value.map(|s| s.trim().to_string());
    let poll_label = spec.label;
    let poll_fallback_url = spec.fallback_cookie_url;
    let poll_ms = spec.poll_interval_ms.max(250);
    let log_scope = spec.log_scope;

    let poll_handle = tauri::async_runtime::spawn(async move {
        let dur = Duration::from_millis(poll_ms);
        let mut interval = tokio::time::interval_at(tokio::time::Instant::now() + dur, dur);
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut logged_stale_skip = false;
        loop {
            tokio::select! {
                _ = &mut stop_rx => break,
                _ = interval.tick() => {}
                msg = notify_rx.recv() => {
                    if msg.is_none() {
                        break;
                    }
                }
            }
            if let Some(found) = read_cookies_via_main_thread(
                &app_for_poll,
                poll_label,
                poll_fallback_url,
                &extractor_arc,
            )
            .await
            {
                if ignored_prev
                    .as_deref()
                    .is_some_and(|prev| !prev.is_empty() && prev == found.trim())
                {
                    if !logged_stale_skip {
                        logging::info(
                            log_scope,
                            "Ignored stale cookie matching previously stored credential; waiting for fresh sign-in",
                        );
                        logged_stale_skip = true;
                    }
                    continue;
                }
                if let Some(sender) = result_for_poll.lock().ok().and_then(|mut g| g.take()) {
                    let _ = sender.send(Ok(found));
                }
                break;
            }
        }
    });

    let (build_tx, build_rx) = oneshot::channel::<Result<(), String>>();
    let app_for_build = app.clone();
    let trigger_hosts = spec.trigger_hosts;
    let clear_domains = spec.cookie_domains_to_clear;
    let build_label = spec.label;
    let build_title = spec.title;
    let build_w = spec.width;
    let build_h = spec.height;
    let build_args = spec.additional_browser_args_windows;

    if let Err(e) = app.run_on_main_thread(move || {
        let built = build_isolated_webview_window(
            &app_for_build,
            IsolatedWindowConfig {
                log_scope,
                label: build_label,
                title: build_title,
                profile_path: &prof_dir,
                profile_id,
                url: start_url,
                width: build_w,
                height: build_h,
                visible: true,
                additional_browser_args_windows: build_args,
            },
            move |_win, payload| {
                let host = payload.url().host_str().unwrap_or_default().to_string();
                if matches!(payload.event(), PageLoadEvent::Finished) {
                    logging::info(log_scope, &format!("Sign-in page finished load host={host}"));
                    if host_matches_trigger(&host, trigger_hosts) {
                        let _ = notify_tx.send(());
                    }
                }
            },
        );
        match built {
            Ok(win) => {
                logging::info(log_scope, "Sign-in webview opened cleanly");
                if needs_cookie_clear {
                    clear_domain_cookies_sync(&win, clear_domains);
                    let _ = std::fs::remove_file(&clear_marker);
                }
                win.on_window_event(move |event| {
                    if matches!(
                        event,
                        tauri::WindowEvent::CloseRequested { .. } | tauri::WindowEvent::Destroyed
                    ) {
                        if let Some(sender) = cancel_event_slot.lock().ok().and_then(|mut g| g.take())
                        {
                            let _ = sender.send(Err(
                                "Sign-in window closed before completing login.".to_string(),
                            ));
                        }
                    }
                });
                let _ = build_tx.send(Ok(()));
            }
            Err(e) => {
                logging::error(log_scope, &format!("Sign-in webview build error: {e}"));
                let _ = build_tx.send(Err(e));
            }
        }
    }) {
        let _ = stop_tx.send(());
        poll_handle.abort();
        let _ = done_tx.send(true);
        let mut active = active_slot.lock().await;
        *active = None;
        return Err(format!("Failed dispatching sign-in window to UI thread: {e}"));
    }

    let build_res = build_rx
        .await
        .map_err(|_| "Sign-in window creation channel dropped.".to_string())?;
    if let Err(err_msg) = build_res {
        let _ = stop_tx.send(());
        poll_handle.abort();
        let _ = done_tx.send(true);
        let mut active = active_slot.lock().await;
        *active = None;
        return Err(err_msg);
    }

    let outcome = tokio::select! {
        res = tokio::time::timeout(Duration::from_secs(300), &mut result_rx) => {
            match res {
                Ok(Ok(inner)) => inner,
                Ok(Err(_)) => Err("Sign-in channel closed unexpectedly.".to_string()),
                Err(_) => Err("Sign-in timed out.".to_string()),
            }
        }
        _ = &mut cancel_rx => {
            Err("Sign-in canceled.".to_string())
        }
    };

    let _ = stop_tx.send(());
    poll_handle.abort();
    destroy_webview_window(app, spec.label).await;
    let _ = done_tx.send(true);
    {
        let mut active = active_slot.lock().await;
        *active = None;
    }

    match outcome {
        Ok(val) => Ok(Some(val)),
        Err(reason) => {
            logging::warn(spec.log_scope, &format!("Sign-in ended without completion: {reason}"));
            Ok(None)
        }
    }
}
