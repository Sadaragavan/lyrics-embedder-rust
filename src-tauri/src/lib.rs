pub mod audio;
pub mod auth;
pub mod commands;
pub mod library;
pub mod logging;
pub mod lyrics;
pub mod persistence;
pub mod providers;
pub mod services;
pub mod state;
pub mod types;

#[cfg(test)]
mod tests;

use std::path::PathBuf;
use std::sync::Arc;

use tauri::{webview::PageLoadEvent, Manager};

use audio::media_protocol::handle_media_request;
use state::AppState;

fn resolve_user_data_dir(app: &tauri::App) -> PathBuf {
    if let Ok(custom) = std::env::var("LRC_EMBEDDER_USER_DATA_DIR") {
        let trimmed = custom.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    app.path()
        .app_data_dir()
        .unwrap_or_else(|_| dirs::data_dir().unwrap_or_else(std::env::temp_dir).join("Lyrics Embedder 4"))
}

pub fn decode_media_track_id(raw_uri_path: &str) -> String {
    let trimmed = raw_uri_path.trim_start_matches('/');
    let decoded_once = urlencoding::decode(trimmed)
        .map(|c| c.into_owned())
        .unwrap_or_else(|_| trimmed.to_string());
    let stripped = decoded_once
        .trim_start_matches('/')
        .strip_prefix("track/")
        .unwrap_or(decoded_once.trim_start_matches('/'));
    urlencoding::decode(stripped)
        .map(|c| c.into_owned())
        .unwrap_or_else(|_| stripped.to_string())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    logging::install_panic_hook();
    let is_smoke_test = std::env::args().any(|a| a == "--smoke-test");

    let mut builder = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .register_asynchronous_uri_scheme_protocol("media", |ctx, request, responder| {
            let state = ctx.app_handle().state::<Arc<AppState>>().inner().clone();
            tauri::async_runtime::spawn(async move {
                let track_id = decode_media_track_id(request.uri().path());

                let (resolved_path, allowed_folders) = {
                    if let Ok(guard) = state.library.read() {
                        (
                            guard.track_path_by_id.get(&track_id).cloned(),
                            guard.folders.clone(),
                        )
                    } else {
                        (None, Vec::new())
                    }
                };

                if resolved_path.is_none() {
                    logging::warn(
                        "media",
                        &format!(
                            "Track ID not found for media {} (track_id={})",
                            request.method(),
                            track_id
                        ),
                    );
                }

                let response = handle_media_request(
                    &request,
                    resolved_path.as_deref(),
                    &allowed_folders,
                );
                responder.respond(response);
            });
        })
        .setup(move |app| {
            let user_data_dir = resolve_user_data_dir(app);
            let log_path = logging::init(&user_data_dir);
            logging::info(
                "app",
                &format!(
                    "Lyrics Embedder 4 started (smoke_test={}, log={})",
                    is_smoke_test,
                    log_path.display()
                ),
            );
            let app_state = Arc::new(AppState::initialize(user_data_dir));
            app.manage(app_state);

            if is_smoke_test {
                if let Some(win) = app.get_webview_window("main") {
                    let _ = win.hide();
                } else {
                    app.handle().exit(1);
                }
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_library_state,
            commands::add_folder_dialog,
            commands::add_folder,
            commands::remove_folder,
            commands::rescan_library,
            commands::save_track_lyrics,
            commands::confirm_layer_roles,
            commands::import_lrc_dialog,
            commands::export_lyrics,
            commands::ai_transform_lyrics,
            commands::load_drafts,
            commands::save_draft,
            commands::delete_draft,
            commands::search_lyrics,
            commands::cancel_search,
            commands::retry_provider_search,
            commands::batch_fetch_lyrics,
            commands::batch_cancel_fetch,
            commands::get_batch_plan,
            commands::batch_save_lyrics,
            commands::update_settings,
            commands::reset_settings,
            commands::get_secrets_status,
            commands::set_secret,
            commands::delete_secret,
            commands::ack_save_unload,
            commands::get_blocked_network_requests,
            commands::search_ytm_video_id,
            commands::confirm_ytm_video_id,
            commands::clear_ytm_video_id,
            commands::get_ytm_video_id,
            commands::ytm_sign_in,
            commands::ytm_sign_out,
            commands::ytm_get_auth_status,
            commands::ytm_set_show_prompt,
            commands::ytm_cancel_sign_in,
            commands::fetch_musixmatch_token,
            commands::musixmatch_sign_in,
            commands::musixmatch_cancel_sign_in,
            commands::netease_sign_in,
            commands::netease_cancel_sign_in,
            commands::netease_sign_out,
            commands::list_removed_lyrics,
            commands::remove_lyric,
            commands::restore_removed_lyrics,
            commands::restore_all_removed_lyrics,
            commands::log_client_event,
        ]);

    if is_smoke_test {
        builder = builder.plugin(
            tauri::plugin::Builder::<tauri::Wry, ()>::new("smoke-hook")
                .on_page_load(|webview, payload| {
                    if webview.label() == "main" && matches!(payload.event(), PageLoadEvent::Finished) {
                        let app = webview.app_handle().clone();
                        if std::env::var("LRC_EMBEDDER_SMOKE_YTM_WEBVIEW").as_deref() == Ok("1") {
                            let state = app.state::<Arc<AppState>>().inner().clone();
                            tauri::async_runtime::spawn(async move {
                                match crate::auth::ytmusic_webview::verify_ytm_login_webview_creation(
                                    &app,
                                    &state.user_data_dir,
                                )
                                .await
                                {
                                    Ok(()) => app.exit(0),
                                    Err(e) => {
                                        eprintln!("YTM WebView2 smoke failure: {e}");
                                        app.exit(2);
                                    }
                                }
                            });
                        } else {
                            app.exit(0);
                        }
                    }
                })
                .build(),
        );
    }

    builder
        .run(tauri::generate_context!())
        .expect("error while running Lyrics Embedder 4");
}
