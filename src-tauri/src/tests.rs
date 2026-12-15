use std::collections::HashSet;
use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use base64::Engine as _;

use crate::audio::media_protocol::handle_media_request;
use crate::audio::path_auth::{authorize_audio_path, is_temp_artifact_name};
use crate::audio::save_pipeline::{run_save_pipeline, SavePipelineInput, UnloadForSaveFn};
use crate::audio::taglib_handler::{
    read_audio_tags, verify_written_audio_lyrics, write_audio_lyrics_to_file,
};
use crate::auth::musixmatch_auth::{
    extract_musixmatch_session_from_cookies, extract_musixmatch_session_from_html,
    extract_musixmatch_token_from_cookies, fetch_and_save_musixmatch_token,
    is_valid_musixmatch_user_token, parse_musixmatch_manual_input, DEFAULT_MXM_APP_ID,
};
use crate::auth::netease_webview::{
    extract_netease_music_u_cookie, normalize_netease_music_u,
};
use crate::auth::webview_session::{should_allow_popup_url, CookiePair};
use crate::auth::ytmusic_webview::extract_authenticated_ytm_cookie_header;
use crate::library::scanner::scan_library_folders;
use crate::logging::{sanitize_log_message, write_log_line_to_paths};
use crate::lyrics::{
    build_evaluated_candidate, check_timestamp_sanity, compute_lyric_fingerprint,
    deduplicate_and_sort_candidates, detect_part_number_mismatch, extract_part_numbers,
    parse_lyrics, pick_video, serialize_lyrics, EvaluatedCandidateDraft, VideoHit, VideoTarget,
};
use crate::persistence::dpapi::{DpapiAdapter, SystemDpapiAdapter};
use crate::persistence::settings_store::validate_boidu_base_url;
use crate::persistence::{
    validate_ai_base_url, DraftsStore, LayerRecordStore, RemovedLyricsStore, ResolvedSecrets,
    SecretsStore, SettingsStore,
};
use crate::persistence::settings_store::{
    create_default_settings, default_priority_order, sanitize_settings,
};
use crate::providers::adapters::musixmatch_signing::{
    clear_signing_cache_for_origin, extract_signing_bundle_from_js, hmac_sha256,
    seed_expired_signing_cache_for_test, sign_musixmatch_url, utc_yyyymmdd_from_unix_secs,
};
use crate::providers::adapters::{
    boidu, kugou, limusic, lrclib, lyricsplus, musixmatch, netease, qqmusic, unison,
    ytmusic_innertube,
};
use crate::providers::http_client::ProviderHttpClient;
use crate::providers::orchestrator::{
    merge_retry_result, query_variants, run_single_provider, search_track_with_priority,
    split_trailing_by_artist, strip_known_artist_suffix, OrchestratorConfig,
};
use crate::providers::qrc_crypto::{
    decode_kugou_krc_bytes, decode_qqmusic_qrc_hex, decrypt_netease_eapi_bytes,
    encrypt_netease_eapi_params,
};
use crate::providers::search_cache::{build_search_cache_key, LyricsSearchCache};
use crate::services::batch_service::{link_sure_videos, BatchService};
use crate::services::network_blocker::NetworkBlockerService;
use crate::state::AppState;
use crate::types::{
    AppSettings, AudioFormat, BatchFetchItemResult, BatchFetchStatus, BatchProgressUpdate,
    BatchSaveTrackInput, BatchTrackUpdate, DraftEntry, LyricLayerRole, LyricSourceKind, LyricStatusBadge, LyricType,
    ProviderConfig, ProviderErrorCode, ProviderId, ProviderSearchCandidate, ProviderSearchQuery,
    PriorityEntry, ProviderSearchResult, RemoveLyricInput, SaveMode, SecretKeyName, TrackInfo,
    TrackMetadata,
};

fn make_temp_dir(prefix: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("{prefix}-{}", uuid::Uuid::new_v4()));
    fs::create_dir_all(&dir).unwrap();
    dir
}

// Synthetic binary builders matching our Node audio-fixtures generators cleanly in Rust tests
fn create_wav_bytes(samples: usize) -> Vec<u8> {
    let data_size = (samples * 2) as u32;
    let mut b = Vec::with_capacity(44 + data_size as usize);
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data_size).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&44100u32.to_le_bytes());
    b.extend_from_slice(&(44100u32 * 2).to_le_bytes());
    b.extend_from_slice(&2u16.to_le_bytes());
    b.extend_from_slice(&16u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data_size.to_le_bytes());
    b.resize(44 + data_size as usize, 0);
    b
}

fn create_flac_bytes(title: &str, artist: &str, lyrics: Option<&str>) -> Vec<u8> {
    let mut comments = vec![format!("TITLE={title}"), format!("ARTIST={artist}")];
    if let Some(l) = lyrics {
        comments.push(format!("LYRICS={l}"));
    }
    let mut vc = Vec::new();
    let vendor = b"LyricsEmbedder4";
    vc.extend_from_slice(&(vendor.len() as u32).to_le_bytes());
    vc.extend_from_slice(vendor);
    vc.extend_from_slice(&(comments.len() as u32).to_le_bytes());
    for c in comments {
        vc.extend_from_slice(&(c.len() as u32).to_le_bytes());
        vc.extend_from_slice(c.as_bytes());
    }

    let mut si = [0u8; 34];
    si[0..2].copy_from_slice(&4096u16.to_be_bytes());
    si[2..4].copy_from_slice(&4096u16.to_be_bytes());
    let packed: u64 = (44100u64 << 44) | (15u64 << 36) | 44100u64;
    si[10..18].copy_from_slice(&packed.to_be_bytes());

    let mut out = Vec::new();
    out.extend_from_slice(b"fLaC");
    out.extend_from_slice(&[0x00, 0x00, 0x00, 34]);
    out.extend_from_slice(&si);
    let vc_len = vc.len() as u32;
    out.push(0x84);
    out.push(((vc_len >> 16) & 0xff) as u8);
    out.push(((vc_len >> 8) & 0xff) as u8);
    out.push((vc_len & 0xff) as u8);
    out.extend_from_slice(&vc);
    out
}

fn build_id3_text_frame(id: &[u8; 4], text: &str) -> Vec<u8> {
    let mut payload = vec![0x03u8]; // UTF-8
    payload.extend_from_slice(text.as_bytes());
    let mut frame = Vec::new();
    frame.extend_from_slice(id);
    frame.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    frame.extend_from_slice(&[0, 0]);
    frame.extend_from_slice(&payload);
    frame
}

fn build_id3_uslt_frame(desc: &str, text: &str) -> Vec<u8> {
    let mut payload = vec![0x03u8];
    payload.extend_from_slice(b"eng");
    payload.extend_from_slice(desc.as_bytes());
    payload.push(0x00);
    payload.extend_from_slice(text.as_bytes());
    let mut frame = Vec::new();
    frame.extend_from_slice(b"USLT");
    frame.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    frame.extend_from_slice(&[0, 0]);
    frame.extend_from_slice(&payload);
    frame
}

fn create_mp3_bytes(title: &str, artist: &str, uslt_frames: &[(&str, &str)]) -> Vec<u8> {
    let mut frames = Vec::new();
    frames.extend_from_slice(&build_id3_text_frame(b"TIT2", title));
    frames.extend_from_slice(&build_id3_text_frame(b"TPE1", artist));
    for (desc, txt) in uslt_frames {
        frames.extend_from_slice(&build_id3_uslt_frame(desc, txt));
    }
    let sz = frames.len() as u32;
    let syncsafe = [
        ((sz >> 21) & 0x7f) as u8,
        ((sz >> 14) & 0x7f) as u8,
        ((sz >> 7) & 0x7f) as u8,
        (sz & 0x7f) as u8,
    ];
    let mut out = Vec::new();
    out.extend_from_slice(b"ID3");
    out.extend_from_slice(&[3, 0, 0]);
    out.extend_from_slice(&syncsafe);
    out.extend_from_slice(&frames);
    let mut mp3_frame = vec![0u8; 417];
    mp3_frame[0..4].copy_from_slice(&[0xff, 0xfb, 0x90, 0x00]);
    for _ in 0..10 {
        out.extend_from_slice(&mp3_frame);
    }
    out
}

fn ogg_crc(data: &[u8]) -> u32 {
    let mut crc = 0u32;
    for &b in data {
        crc ^= (b as u32) << 24;
        for _ in 0..8 {
            crc = if (crc & 0x8000_0000) != 0 {
                (crc << 1) ^ 0x04c1_1db7
            } else {
                crc << 1
            };
        }
    }
    crc
}

fn build_ogg_page(packet: &[u8], header_type: u8, granule: u64, serial: u32, seq: u32) -> Vec<u8> {
    let mut segs = Vec::new();
    let mut rem = packet.len();
    while rem >= 255 {
        segs.push(255u8);
        rem -= 255;
    }
    segs.push(rem as u8);
    let mut page = Vec::with_capacity(27 + segs.len() + packet.len());
    page.extend_from_slice(b"OggS");
    page.push(0);
    page.push(header_type);
    page.extend_from_slice(&granule.to_le_bytes());
    page.extend_from_slice(&serial.to_le_bytes());
    page.extend_from_slice(&seq.to_le_bytes());
    page.extend_from_slice(&0u32.to_le_bytes());
    page.push(segs.len() as u8);
    page.extend_from_slice(&segs);
    page.extend_from_slice(packet);
    let crc = ogg_crc(&page);
    page[22..26].copy_from_slice(&crc.to_le_bytes());
    page
}

fn create_opus_bytes(title: &str, artist: &str) -> Vec<u8> {
    let mut head = [0u8; 19];
    head[0..8].copy_from_slice(b"OpusHead");
    head[8] = 1;
    head[9] = 1;
    head[10..12].copy_from_slice(&312u16.to_le_bytes());
    head[12..16].copy_from_slice(&48000u32.to_le_bytes());

    let comments = [format!("TITLE={title}"), format!("ARTIST={artist}")];
    let mut tags = Vec::new();
    tags.extend_from_slice(b"OpusTags");
    let v = b"LyricsEmbedder4";
    tags.extend_from_slice(&(v.len() as u32).to_le_bytes());
    tags.extend_from_slice(v);
    tags.extend_from_slice(&(comments.len() as u32).to_le_bytes());
    for c in comments {
        tags.extend_from_slice(&(c.len() as u32).to_le_bytes());
        tags.extend_from_slice(c.as_bytes());
    }

    let mut out = Vec::new();
    out.extend_from_slice(&build_ogg_page(&head, 0x02, 0, 1, 0));
    out.extend_from_slice(&build_ogg_page(&tags, 0x00, 0, 1, 1));
    out.extend_from_slice(&build_ogg_page(&[0xf8, 0xff, 0xfe], 0x04, 960, 1, 2));
    out
}

fn mp4_box(tag: &[u8; 4], parts: &[&[u8]]) -> Vec<u8> {
    let body_len: usize = parts.iter().map(|p| p.len()).sum();
    let mut b = Vec::with_capacity(8 + body_len);
    b.extend_from_slice(&((8 + body_len) as u32).to_be_bytes());
    b.extend_from_slice(tag);
    for p in parts {
        b.extend_from_slice(p);
    }
    b
}

fn mp4_full_box(tag: &[u8; 4], version: u8, flags: u32, parts: &[&[u8]]) -> Vec<u8> {
    let mut hdr = vec![version, ((flags >> 16) & 0xff) as u8, ((flags >> 8) & 0xff) as u8, (flags & 0xff) as u8];
    for p in parts {
        hdr.extend_from_slice(p);
    }
    mp4_box(tag, &[&hdr])
}

fn mp4_ilst_text(tag: &[u8; 4], text: &str) -> Vec<u8> {
    let data = mp4_full_box(b"data", 0, 1, &[&[0u8; 4], text.as_bytes()]);
    mp4_box(tag, &[&data])
}

fn mp4_ilst_freeform(mean: &str, name: &str, text: &str) -> Vec<u8> {
    let m = mp4_full_box(b"mean", 0, 0, &[mean.as_bytes()]);
    let n = mp4_full_box(b"name", 0, 0, &[name.as_bytes()]);
    let d = mp4_full_box(b"data", 0, 1, &[&[0u8; 4], text.as_bytes()]);
    mp4_box(b"----", &[&m, &n, &d])
}

fn create_m4a_bytes(title: &str, artist: &str, freeform: Option<(&str, &str, &str)>) -> Vec<u8> {
    let ftyp = mp4_box(b"ftyp", &[b"M4A ", &[0u8; 4], b"M4A ", b"mp42", b"isom"]);
    let mut mvhd_b = [0u8; 96];
    mvhd_b[8..12].copy_from_slice(&44100u32.to_be_bytes());
    mvhd_b[12..16].copy_from_slice(&44100u32.to_be_bytes());
    mvhd_b[16..20].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    mvhd_b[20..22].copy_from_slice(&0x0100u16.to_be_bytes());
    mvhd_b[32..36].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    mvhd_b[48..52].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    mvhd_b[64..68].copy_from_slice(&0x4000_0000u32.to_be_bytes());
    mvhd_b[92..96].copy_from_slice(&2u32.to_be_bytes());
    let mvhd = mp4_full_box(b"mvhd", 0, 0, &[&mvhd_b]);

    let mut tkhd_b = [0u8; 80];
    tkhd_b[8..12].copy_from_slice(&1u32.to_be_bytes());
    tkhd_b[16..20].copy_from_slice(&44100u32.to_be_bytes());
    tkhd_b[32..34].copy_from_slice(&0x0100u16.to_be_bytes());
    tkhd_b[36..40].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    tkhd_b[52..56].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    tkhd_b[68..72].copy_from_slice(&0x4000_0000u32.to_be_bytes());
    let tkhd = mp4_full_box(b"tkhd", 0, 7, &[&tkhd_b]);

    let mut mdhd_b = [0u8; 20];
    mdhd_b[8..12].copy_from_slice(&44100u32.to_be_bytes());
    mdhd_b[12..16].copy_from_slice(&44100u32.to_be_bytes());
    mdhd_b[16..18].copy_from_slice(&0x55c4u16.to_be_bytes());
    let mdhd = mp4_full_box(b"mdhd", 0, 0, &[&mdhd_b]);
    let hdlr_s = mp4_full_box(b"hdlr", 0, 0, &[&[0u8; 4], b"soun", &[0u8; 12], b"SoundHandler\0"]);
    let smhd = mp4_full_box(b"smhd", 0, 0, &[&[0u8; 4]]);
    let url_b = mp4_full_box(b"url ", 0, 1, &[]);
    let dref = mp4_full_box(b"dref", 0, 0, &[&1u32.to_be_bytes(), &url_b]);
    let dinf = mp4_box(b"dinf", &[&dref]);
    let esds = mp4_full_box(
        b"esds",
        0,
        0,
        &[&[
            0x03, 0x19, 0x00, 0x01, 0x00, 0x04, 0x11, 0x40, 0x15, 0x00, 0x00, 0x00, 0x00, 0x01,
            0xf4, 0x00, 0x00, 0x01, 0xf4, 0x00, 0x05, 0x02, 0x12, 0x10, 0x06, 0x01, 0x02,
        ]],
    );
    let mut mp4a_h = [0u8; 28];
    mp4a_h[6..8].copy_from_slice(&1u16.to_be_bytes());
    mp4a_h[16..18].copy_from_slice(&2u16.to_be_bytes());
    mp4a_h[18..20].copy_from_slice(&16u16.to_be_bytes());
    mp4a_h[24..28].copy_from_slice(&(44100u32 << 16).to_be_bytes());
    let mp4a = mp4_box(b"mp4a", &[&mp4a_h, &esds]);
    let stsd = mp4_full_box(b"stsd", 0, 0, &[&1u32.to_be_bytes(), &mp4a]);
    let mut stts_b = [0u8; 12];
    stts_b[0..4].copy_from_slice(&1u32.to_be_bytes());
    stts_b[4..8].copy_from_slice(&1u32.to_be_bytes());
    stts_b[8..12].copy_from_slice(&44100u32.to_be_bytes());
    let stts = mp4_full_box(b"stts", 0, 0, &[&stts_b]);
    let mut stsc_b = [0u8; 16];
    stsc_b[0..4].copy_from_slice(&1u32.to_be_bytes());
    stsc_b[4..8].copy_from_slice(&1u32.to_be_bytes());
    stsc_b[8..12].copy_from_slice(&1u32.to_be_bytes());
    stsc_b[12..16].copy_from_slice(&1u32.to_be_bytes());
    let stsc = mp4_full_box(b"stsc", 0, 0, &[&stsc_b]);
    let mut stsz_b = [0u8; 12];
    stsz_b[0..4].copy_from_slice(&8u32.to_be_bytes());
    stsz_b[4..8].copy_from_slice(&1u32.to_be_bytes());
    let stsz = mp4_full_box(b"stsz", 0, 0, &[&stsz_b]);

    let t_atom = mp4_ilst_text(b"\xa9nam", title);
    let a_atom = mp4_ilst_text(b"\xa9ART", artist);
    let mut ilst_parts: Vec<Vec<u8>> = vec![t_atom, a_atom];
    if let Some((mean, name, val)) = freeform {
        ilst_parts.push(mp4_ilst_freeform(mean, name, val));
    }
    let ilst_refs: Vec<&[u8]> = ilst_parts.iter().map(Vec::as_slice).collect();
    let ilst = mp4_box(b"ilst", &ilst_refs);
    let hdlr_m = mp4_full_box(b"hdlr", 0, 0, &[&[0u8; 4], b"mdir", b"appl", &[0u8; 9]]);
    let meta = mp4_full_box(b"meta", 0, 0, &[&hdlr_m, &ilst]);
    let udta = mp4_box(b"udta", &[&meta]);

    let build_moov = |offset: u32| {
        let mut stco_b = [0u8; 8];
        stco_b[0..4].copy_from_slice(&1u32.to_be_bytes());
        stco_b[4..8].copy_from_slice(&offset.to_be_bytes());
        let stco = mp4_full_box(b"stco", 0, 0, &[&stco_b]);
        let stbl = mp4_box(b"stbl", &[&stsd, &stts, &stsc, &stsz, &stco]);
        let minf = mp4_box(b"minf", &[&smhd, &dinf, &stbl]);
        let mdia = mp4_box(b"mdia", &[&mdhd, &hdlr_s, &minf]);
        let trak = mp4_box(b"trak", &[&tkhd, &mdia]);
        mp4_box(b"moov", &[&mvhd, &trak, &udta])
    };
    let draft = build_moov(0);
    let moov = build_moov((ftyp.len() + draft.len() + 8) as u32);
    let mdat = mp4_box(b"mdat", &[&[0u8; 8]]);
    [ftyp, moov, mdat].concat()
}

#[test]
fn test_lyrics_parse_offset_roles_and_serialize() {
    let raw = "[ti:Test]\n[offset:500]\n[00:01.00]<00:01.00>Hello <00:01.40>world\n[00:01.00]Bonjour le monde\n[00:01.00]haro warudo";
    let doc = parse_lyrics(raw);
    assert_eq!(doc.lyric_type, LyricType::Word);
    assert_eq!(doc.offset_applied_ms, 500);
    assert_eq!(doc.lines[0].time_ms, Some(1500));
    let out_strip = serialize_lyrics(&doc, false);
    assert!(!out_strip.contains("<00:"));
    assert!(!out_strip.contains("[offset:"));
}

#[test]
fn test_dpapi_secrets_and_removed_stores() {
    let dir = make_temp_dir("le4-stores");
    let dpapi = Arc::new(SystemDpapiAdapter);
    let enc = dpapi.protect(b"super-secret-value").unwrap();
    assert_ne!(enc, b"super-secret-value");
    assert_eq!(dpapi.unprotect(&enc).unwrap(), b"super-secret-value");

    let secrets = SecretsStore::new(&dir, dpapi.clone());
    let status = secrets
        .set_secret(SecretKeyName::MusixmatchToken, "mx-token-123")
        .unwrap();
    assert!(status.has_musixmatch_token);
    assert_eq!(
        secrets.get_resolved().musixmatch_token.as_deref(),
        Some("mx-token-123")
    );
    secrets.delete_secret(SecretKeyName::MusixmatchToken).unwrap();
    assert!(!secrets.get_status().has_musixmatch_token);

    let removed = RemovedLyricsStore::new(&dir);
    let recs = removed
        .add(RemoveLyricInput {
            raw_lyrics: "[00:01.00]Bad lyric".to_string(),
            provider: ProviderId::Lrclib,
            title: "Song".to_string(),
            artist: "Artist".to_string(),
            album: "".to_string(),
            lyric_type: LyricType::Synced,
            line_count: 1,
        })
        .unwrap();
    assert_eq!(recs.len(), 1);
    assert_eq!(
        recs[0].fingerprint,
        compute_lyric_fingerprint("[00:01.00]Bad lyric")
    );

    let settings_store = SettingsStore::new(&dir);
    let defaults = settings_store.load();
    let limusic = defaults
        .providers
        .iter()
        .find(|p| p.id == ProviderId::Limusic)
        .unwrap();
    assert!(limusic.enabled);
    assert!(validate_ai_base_url("https://api.openai.com/v1").is_some());
    assert!(validate_ai_base_url("http://127.0.0.1:11434/v1").is_some());
    assert!(validate_ai_base_url("http://example.com/v1").is_none());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_path_auth_and_media_protocol_ranges() {
    let dir = make_temp_dir("le4-media");
    let music = dir.join("music");
    let outside = dir.join("outside");
    fs::create_dir_all(&music).unwrap();
    fs::create_dir_all(&outside).unwrap();

    let wav_p = music.join("test.wav");
    let out_p = outside.join("secret.wav");
    fs::write(&wav_p, create_wav_bytes(500)).unwrap();
    fs::write(&out_p, create_wav_bytes(500)).unwrap();

    let allowed = vec![music.to_string_lossy().to_string()];
    assert!(authorize_audio_path(&wav_p, &allowed).is_ok());
    assert!(authorize_audio_path(&out_p, &allowed).is_err());
    assert!(is_temp_artifact_name(".tmp.track.flac"));
    assert!(is_temp_artifact_name("~$file.mp3"));

    let req_range = http::Request::builder()
        .method("GET")
        .header("Range", "bytes=0-15")
        .body(Vec::new())
        .unwrap();
    let resp_206 = handle_media_request(&req_range, Some(&wav_p), &allowed);
    assert_eq!(resp_206.status(), http::StatusCode::PARTIAL_CONTENT);
    assert_eq!(resp_206.body().len(), 16);

    let req_oob = http::Request::builder()
        .method("GET")
        .header("Range", "bytes=999999-")
        .body(Vec::new())
        .unwrap();
    assert_eq!(
        handle_media_request(&req_oob, Some(&wav_p), &allowed).status(),
        http::StatusCode::RANGE_NOT_SATISFIABLE
    );

    let req_head = http::Request::builder()
        .method("HEAD")
        .body(Vec::new())
        .unwrap();
    let resp_head = handle_media_request(&req_head, Some(&wav_p), &allowed);
    assert_eq!(resp_head.status(), http::StatusCode::OK);
    assert!(resp_head.body().is_empty());

    assert_eq!(
        handle_media_request(&req_head, Some(&out_p), &allowed).status(),
        http::StatusCode::FORBIDDEN
    );

    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn test_lofty_tags_save_pipeline_and_scanner_across_formats() {
    let dir = make_temp_dir("le4-audio");
    let music = dir.join("lib");
    let app_data = dir.join("appdata");
    fs::create_dir_all(&music).unwrap();
    fs::create_dir_all(&app_data).unwrap();

    let flac_p = music.join("track.flac");
    let opus_p = music.join("track.opus");
    let m4a_p = music.join("track.m4a");
    let mp3_p = music.join("track.mp3");
    let wav_p = music.join("track.wav");
    fs::write(&flac_p, create_flac_bytes("T1", "A1", None)).unwrap();
    fs::write(&opus_p, create_opus_bytes("T2", "A2")).unwrap();
    fs::write(
        &m4a_p,
        create_m4a_bytes(
            "T4",
            "A4",
            Some(("com.apple.iTunes", "LYRICS-EXTRA", "Old freeform atom")),
        ),
    )
    .unwrap();
    fs::write(
        &mp3_p,
        create_mp3_bytes("T3", "A3", &[("", "[00:01.00]Primary"), ("spa", "Extra")]),
    )
    .unwrap();
    let wav_bytes = create_wav_bytes(300);
    fs::write(&wav_p, &wav_bytes).unwrap();

    // Test read + write + verify on FLAC, OPUS & M4A (including freeform LYRICS* removal!)
    for p in [&flac_p, &opus_p, &m4a_p] {
        write_audio_lyrics_to_file(p, "[00:02.00]Synced line", true).unwrap();
        assert!(verify_written_audio_lyrics(p, "[00:02.00]Synced line", true).unwrap());
    }

    // Test MP3 secondary USLT cleanup flag
    let mp3_before = read_audio_tags(&mp3_p).unwrap();
    assert_eq!(mp3_before.format, AudioFormat::Mp3);
    assert_eq!(mp3_before.extra_lyric_tags.len(), 1);
    write_audio_lyrics_to_file(&mp3_p, "[00:03.00]Updated MP3", true).unwrap();
    let mp3_after = read_audio_tags(&mp3_p).unwrap();
    assert_eq!(
        mp3_after.embedded_lyrics_raw.as_deref(),
        Some("[00:03.00]Updated MP3")
    );
    assert!(mp3_after.extra_lyric_tags.is_empty());

    // Run save pipeline on WAV (forces sidecar) & FLAC with backup + draft cleanup + layer record
    let dpapi = Arc::new(SystemDpapiAdapter);
    let drafts = DraftsStore::new(&app_data);
    let layers = LayerRecordStore::new(&app_data, dpapi);
    let settings = SettingsStore::new(&app_data).load();
    let allowed = vec![music.to_string_lossy().to_string()];
    let unload: UnloadForSaveFn = Arc::new(|_| Box::pin(async {}));

    drafts
        .save_draft(DraftEntry {
            track_id: "t-flac".to_string(),
            file_path: flac_p.to_string_lossy().to_string(),
            raw_text: "draft".to_string(),
            keep_word_timestamps: true,
            updated_at_ms: 1,
        })
        .unwrap();

    let flac_save = run_save_pipeline(
        SavePipelineInput {
            track_id: "t-flac".to_string(),
            file_path: flac_p.to_string_lossy().to_string(),
            raw_lyrics: "[00:01.00]Line\n[00:01.00]Linea".to_string(),
            mode: SaveMode::Both,
            remove_extra_lyric_tags: true,
            create_backup: true,
            line_roles: Some(vec![vec![LyricLayerRole::Primary, LyricLayerRole::Translation]]),
        },
        &allowed,
        &settings,
        &drafts,
        &layers,
        &unload,
    )
    .await;
    assert!(flac_save.ok);
    assert!(flac_save.wrote_embedded);
    assert!(flac_save.wrote_sidecar);
    assert!(flac_save.backup_path.is_some());
    assert!(drafts.load().is_empty());

    let wav_save = run_save_pipeline(
        SavePipelineInput {
            track_id: "t-wav".to_string(),
            file_path: wav_p.to_string_lossy().to_string(),
            raw_lyrics: "[00:01.00]Wave line".to_string(),
            mode: SaveMode::Embedded,
            remove_extra_lyric_tags: true,
            create_backup: false,
            line_roles: None,
        },
        &allowed,
        &settings,
        &drafts,
        &layers,
        &unload,
    )
    .await;
    assert!(wav_save.ok);
    assert!(!wav_save.wrote_embedded);
    assert!(wav_save.wrote_sidecar);
    assert_eq!(fs::read(&wav_p).unwrap(), wav_bytes);
    assert_eq!(
        fs::read_to_string(music.join("track.lrc")).unwrap(),
        "[00:01.00]Wave line"
    );

    let (tracks, stats) = scan_library_folders(&allowed, &[], &layers, false);
    assert_eq!(stats.added, 5);
    assert_eq!(tracks.len(), 5);
    let (_, stats2) = scan_library_folders(&allowed, &tracks, &layers, false);
    assert_eq!(stats2.re_read, 0);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_crypto_and_ytm_cookie_extraction() {
    let enc = encrypt_netease_eapi_params("/api/test", r#"{"id":1}"#);
    let dec = decrypt_netease_eapi_bytes(&hex::decode(enc).unwrap()).unwrap();
    assert!(dec.contains("/api/test"));

    let mut krc_payload = Vec::new();
    let mut enc_z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    enc_z
        .write_all(b"[1000,500]<0,200,0>Hi <200,300,0>world")
        .unwrap();
    let compressed = enc_z.finish().unwrap();
    krc_payload.extend_from_slice(b"krc1");
    let key = [
        0x40, 0x47, 0x61, 0x77, 0x5e, 0x32, 0x74, 0x47, 0x51, 0x36, 0x31, 0x2d, 0xce, 0xd2, 0x6e,
        0x69,
    ];
    for (i, b) in compressed.iter().enumerate() {
        krc_payload.push(b ^ key[i & 15]);
    }
    let decoded_krc = decode_kugou_krc_bytes(&krc_payload).unwrap();
    let (krc_lrc, _, _, _) = kugou::parse_kugou_krc_text(&decoded_krc);
    assert!(krc_lrc.contains("<00:01.00>Hi <00:01.20>world"));

    let yrc = netease::parse_netease_yrc("[1000,1000](1000,400,0)Hel(1400,600,0)lo");
    assert_eq!(yrc, "[00:01.00]<00:01.00>Hel<00:01.40>lo");

    let qrc = qqmusic::parse_qq_qrc_xml(r#"<Lyric_1 LyricContent="[1000,1000]Hello(1000,500) world(1500,500)"/>"#);
    assert_eq!(qrc, "[00:01.00]<00:01.00>Hello<00:01.50> world");

    let _ = decode_qqmusic_qrc_hex;

    assert!(extract_authenticated_ytm_cookie_header(&[CookiePair {
        name: "PREF".into(),
        value: "1".into(),
        domain: ".youtube.com".into()
    }])
    .is_none());
    let valid_cookie = extract_authenticated_ytm_cookie_header(&[
        CookiePair {
            name: "__Secure-3PAPISID".into(),
            value: "sap123".into(),
            domain: ".youtube.com".into(),
        },
        CookiePair {
            name: "__Secure-3PSID".into(),
            value: "sid456".into(),
            domain: "music.youtube.com".into(),
        },
        CookiePair {
            name: "OTHER".into(),
            value: "ignored".into(),
            domain: "example.com".into(),
        },
    ])
    .unwrap();
    assert!(valid_cookie.contains("__Secure-3PAPISID=sap123"));
    assert!(!valid_cookie.contains("ignored"));

    let host_priority = extract_authenticated_ytm_cookie_header(&[
        CookiePair {
            name: "PREF".into(),
            value: "specific".into(),
            domain: "music.youtube.com".into(),
        },
        CookiePair {
            name: "PREF".into(),
            value: "broad".into(),
            domain: ".youtube.com".into(),
        },
        CookiePair {
            name: "__Secure-1PAPISID".into(),
            value: "sap1".into(),
            domain: ".youtube.com".into(),
        },
        CookiePair {
            name: "__Secure-1PSID".into(),
            value: "sid1".into(),
            domain: ".youtube.com".into(),
        },
    ])
    .unwrap();
    assert!(host_priority.contains("PREF=specific"));
    assert!(!host_priority.contains("PREF=broad"));
}

#[tokio::test]
async fn test_limusic_and_lrclib_offline_adapters() {
    let mut env = ProviderTestEnv::new();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for mut s in listener.incoming().take(5).flatten() {
            let mut buf = [0u8; 2048];
            let _ = s.read(&mut buf);
            let req = String::from_utf8_lossy(&buf);
            let body = if req.contains("/v1/lyrics/vid123") {
                r#"{"origin":"unison","authors":["A1","A2"],"lines":[{"time_ms":1000,"words":[{"text":"Hi ","start_ms":1000,"end_ms":1400},{"text":"there","start_ms":1400,"end_ms":1800}],"translation":"Hola"}]}"#
            } else {
                r#"{"id":1,"trackName":"Song","artistName":"Artist","duration":180,"syncedLyrics":"[00:01.00]Synced line"}"#
            };
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = s.write_all(resp.as_bytes());
        }
    });

    env.set("LRC_EMBEDDER_TEST_LIMUSIC_URL", &format!("http://127.0.0.1:{port}"));
    env.set("LRC_EMBEDDER_TEST_LRCLIB_URL", &format!("http://127.0.0.1:{port}"));
    let _ = Path::new(".");

    let blocker = Arc::new(NetworkBlockerService::from_env());
    let http = ProviderHttpClient::new(blocker);

    let (no_vid, _) = limusic::search(
        &ProviderSearchQuery {
            title: "Song".into(),
            artist: "Artist".into(),
            album: None,
            duration_sec: Some(180.0),
            query_text: None,
            artist_text: None,
            youtube_video_id: None,
            youtube_match_confidence: None,
        },
        5.0,
        &http,
    )
    .await
    .unwrap();
    assert!(no_vid.is_empty());

    let (lim_res, _) = limusic::search(
        &ProviderSearchQuery {
            title: "Song".into(),
            artist: "Artist".into(),
            album: None,
            duration_sec: Some(180.0),
            query_text: None,
            artist_text: None,
            youtube_video_id: Some("vid123".into()),
            youtube_match_confidence: Some("unsure".into()),
        },
        5.0,
        &http,
    )
    .await
    .unwrap();
    assert_eq!(lim_res.len(), 1);
    assert_eq!(lim_res[0].lyric_type, LyricType::Word);
    assert!(!lim_res[0].likely_match);
    assert!(lim_res[0]
        .check_reasons
        .iter()
        .any(|r| r.contains("Unsure YouTube Music video ID match")));
    assert_eq!(
        lim_res[0].attribution.as_ref().unwrap().display_name,
        "Limusic · A1, A2 (via Unison)"
    );

    let (lrc_res, _) = lrclib::search(
        &ProviderSearchQuery {
            title: "Song".into(),
            artist: "Artist".into(),
            album: None,
            duration_sec: Some(180.0),
            query_text: None,
            artist_text: None,
            youtube_video_id: None,
            youtube_match_confidence: None,
        },
        5.0,
        &http,
    )
    .await
    .unwrap();
    assert_eq!(lrc_res.len(), 1);
    assert_eq!(lrc_res[0].lyric_type, LyricType::Synced);
}

#[test]
fn test_redacted_logger_and_media_track_id_decoding() {
    assert_eq!(crate::decode_media_track_id("/abc123def"), "abc123def");
    assert_eq!(
        crate::decode_media_track_id("/track%2Fabc123def"),
        "abc123def"
    );
    assert_eq!(
        crate::decode_media_track_id("track/abc%20123"),
        "abc 123"
    );

    let sanitized = sanitize_log_message(
        "Request failed Cookie: SAPISID=secretvalue123; SID=abc token=mysecret\nnext line",
    );
    assert!(!sanitized.contains("secretvalue123"));
    assert!(!sanitized.contains("mysecret"));
    assert!(!sanitized.contains('\n'));
    assert!(sanitized.contains("[REDACTED]"));

    let dir = make_temp_dir("le4-log");
    let log_p = dir.join("app.log");
    let bak_p = dir.join("app.log.1");
    write_log_line_to_paths(&log_p, &bak_p, "INFO", "test", "hello=world api_key=xyz999");
    let contents = fs::read_to_string(&log_p).unwrap();
    assert!(contents.contains("[INFO] [test] hello=world api_key=[REDACTED]"));
    assert!(!contents.contains("xyz999"));
    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn test_boidu_unison_and_musixmatch_auth_offline() {
    assert_eq!(
        validate_boidu_base_url("http://localhost:8080/getLyrics/").as_deref(),
        Some("http://localhost:8080")
    );
    assert_eq!(
        validate_boidu_base_url("http://127.0.0.1:9000/").as_deref(),
        Some("http://127.0.0.1:9000")
    );
    assert!(validate_boidu_base_url("ftp://bad.host").is_none());

    // Musixmatch validation rejects <16 chars, whitespace/control chars, UpgradeOnly, and all-zero tokens
    assert!(!is_valid_musixmatch_user_token("short123456789"));
    assert!(!is_valid_musixmatch_user_token("validlength_with space123"));
    assert!(!is_valid_musixmatch_user_token("validlength_with\nctrl123"));
    assert!(!is_valid_musixmatch_user_token("UpgradeOnly_token_value"));
    assert!(!is_valid_musixmatch_user_token("00000000000000000000"));
    assert!(is_valid_musixmatch_user_token("240101abcde12345fghij67890"));

    // WebView cookie & HTML extraction: prefers mxm-com-v1.0 over web-desktop-app-v1.0 and ignores -dev / -pp
    let json_cookie = urlencoding::encode(r#"{"user_token":"mxm_real_token_1234567890"}"#).into_owned();
    assert_eq!(
        extract_musixmatch_token_from_cookies(&[CookiePair {
            name: "mxm-com-v1.0".into(),
            value: json_cookie,
            domain: ".musixmatch.com".into(),
        }])
        .as_deref(),
        Some("mxm_real_token_1234567890")
    );
    assert!(extract_musixmatch_token_from_cookies(&[CookiePair {
        name: "musixmatchUserToken".into(),
        value: "0000000000000000".into(),
        domain: "www.musixmatch.com".into(),
    }])
    .is_none());

    let multi_app_cookie = urlencoding::encode(
        r#"{"tokens":{"mxm-com-v1.0-dev":"dev_token_should_ignore_12345","web-desktop-app-v1.0-pp":"pp_token_should_ignore_12345","web-desktop-app-v1.0":"web_desktop_tok_1234567890","mxm-com-v1.0":"mxm_com_preferred_1234567890"}}"#,
    )
    .into_owned();
    let sess = extract_musixmatch_session_from_cookies(&[CookiePair {
        name: "musixmatchUserToken".into(),
        value: multi_app_cookie.clone(),
        domain: ".musixmatch.com".into(),
    }])
    .unwrap();
    assert_eq!(sess.app_id, "mxm-com-v1.0");
    assert_eq!(sess.token, "mxm_com_preferred_1234567890");

    let html_with_next_data = r#"
        <html><head></head><body>
        <script id="__NEXT_DATA__" type="application/json">
        {"props":{"pageProps":{"musixmatchUserToken":{"mxm-com-v1.0-dev":"dev_ignored_1234567890","web-desktop-app-v1.0":"fallback_web_tok_1234567890","mxm-com-v1.0-pp":"pp_ignored_1234567890"}}}}
        </script>
        </body></html>
    "#;
    let html_sess = extract_musixmatch_session_from_html(html_with_next_data).unwrap();
    assert_eq!(html_sess.app_id, "web-desktop-app-v1.0");
    assert_eq!(html_sess.token, "fallback_web_tok_1234567890");

    // Manual raw token paste defaults to mxm-com-v1.0; cookie JSON prefers mxm-com-v1.0
    let manual_raw = parse_musixmatch_manual_input("250101networktabtoken123456").unwrap();
    assert_eq!(manual_raw.app_id, DEFAULT_MXM_APP_ID);
    assert_eq!(manual_raw.token, "250101networktabtoken123456");
    let manual_cookie =
        parse_musixmatch_manual_input(&format!("Cookie: musixmatchUserToken={multi_app_cookie}"))
            .unwrap();
    assert_eq!(manual_cookie.app_id, "mxm-com-v1.0");
    assert_eq!(manual_cookie.token, "mxm_com_preferred_1234567890");
    assert!(parse_musixmatch_manual_input("raw_tok_with\nnewline_123456").is_err());

    // NetEase MUSIC_U cookie normalization & strict rejection of non-MUSIC_U / CR/LF inputs
    assert_eq!(
        normalize_netease_music_u("Cookie: __csrf=abc; MUSIC_U=token_val_999; NMTID=xyz").unwrap(),
        "token_val_999"
    );
    assert_eq!(
        normalize_netease_music_u("token_raw_777").unwrap(),
        "token_raw_777"
    );
    assert!(normalize_netease_music_u("NMTID=only_nmtid_cookie").is_err());
    assert!(normalize_netease_music_u("MUSIC_U=; __csrf=123").is_err());
    assert!(normalize_netease_music_u("token_val\r\nX-Inject: 1").is_err());
    assert_eq!(
        extract_netease_music_u_cookie(&[
            CookiePair {
                name: "NMTID".into(),
                value: "ignored_nmtid".into(),
                domain: ".music.163.com".into(),
            },
            CookiePair {
                name: "MUSIC_U".into(),
                value: "music_u_163".into(),
                domain: ".163.com".into(),
            },
            CookiePair {
                name: "MUSIC_U".into(),
                value: "music_u_sub".into(),
                domain: ".music.163.com".into(),
            },
        ])
        .as_deref(),
        Some("music_u_sub")
    );

    // Offline loopback server verifying Boidu, Unison fallback/503/429, and Musixmatch token.get
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for mut s in listener.incoming().take(20).flatten() {
            let mut buf = [0u8; 4096];
            let _ = s.read(&mut buf);
            let req = String::from_utf8_lossy(&buf);
            let first_line = req.lines().next().unwrap_or("");

            let (status_line, extra_headers, body) = if first_line.contains("/getLyrics") {
                if first_line.contains("keyless-miss") {
                    ("HTTP/1.1 401 Unauthorized", "", r#"{"error":"API key required"}"#)
                } else if first_line.contains("rate-limit") {
                    ("HTTP/1.1 429 Too Many Requests", "Retry-After: 12\r\n", r#"{"error":"slow down"}"#)
                } else if first_line.contains("bad-key")
                    && req.to_ascii_lowercase().contains("x-api-key: wrongkey")
                {
                    ("HTTP/1.1 403 Forbidden", "", r#"{"error":"bad key"}"#)
                } else {
                    ("HTTP/1.1 200 OK", "", r#"{"lyrics":"[00:01.00]Boidu local hit"}"#)
                }
            } else if first_line.contains("/primary-fail/") {
                ("HTTP/1.1 502 Bad Gateway", "", "bad gateway")
            } else if first_line.contains("/fallback-ok/") {
                (
                    "HTTP/1.1 200 OK",
                    "",
                    r#"{"data":{"format":"lrc","lyrics":"[00:02.00]Unison fallback hit"}}"#,
                )
            } else if first_line.contains("/pending/") {
                ("HTTP/1.1 503 Service Unavailable", "Retry-After: 4\r\n", r#"{"code":"LOOKUP_PENDING"}"#)
            } else if first_line.contains("/unison-429/") {
                ("HTTP/1.1 429 Too Many Requests", "Retry-After: 9\r\n", r#"{"error":"rate limit"}"#)
            } else if first_line.contains("/mxm-zero") {
                (
                    "HTTP/1.1 200 OK",
                    "",
                    r#"{"message":{"header":{"status_code":200},"body":{"user_token":"000000000000000000"}}}"#,
                )
            } else if first_line.contains("/mxm-good") {
                (
                    "HTTP/1.1 200 OK",
                    "",
                    r#"{"message":{"header":{"status_code":200},"body":{"user_token":"250101validmxmtoken987654"}}}"#,
                )
            } else {
                ("HTTP/1.1 404 Not Found", "", "")
            };

            let resp = format!(
                "{status_line}\r\nConnection: close\r\nContent-Type: application/json\r\n{extra_headers}Content-Length: {}\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = s.write_all(resp.as_bytes());
            let _ = s.flush();
        }
    });

    let base_url = format!("http://127.0.0.1:{port}");
    let http = ProviderHttpClient::new(Arc::new(NetworkBlockerService::from_env()));
    let empty_secrets = crate::persistence::ResolvedSecrets::default();
    let make_q = |title: &str| ProviderSearchQuery {
        title: title.to_string(),
        artist: "Artist".to_string(),
        album: None,
        duration_sec: Some(180.0),
        query_text: None,
        artist_text: None,
        youtube_video_id: None,
        youtube_match_confidence: None,
    };

    // Boidu: 200 hit on custom base URL
    let (hits, _) = boidu::search(&make_q("hit"), 5.0, Some(&base_url), &empty_secrets, &http)
        .await
        .unwrap();
    assert_eq!(hits.len(), 1);
    assert!(hits[0].raw_lyrics.contains("Boidu local hit"));

    // Boidu: keyless 401 -> clean cache miss (empty vec, Ok)
    let (miss_hits, _) =
        boidu::search(&make_q("keyless-miss"), 5.0, Some(&base_url), &empty_secrets, &http)
            .await
            .unwrap();
    assert!(miss_hits.is_empty());

    // Boidu: keyed 403 -> AuthRequired error
    let keyed_secrets = crate::persistence::ResolvedSecrets {
        boidu_api_key: Some("wrongkey".to_string()),
        ..Default::default()
    };
    let (err_code, _) =
        boidu::search(&make_q("bad-key"), 5.0, Some(&base_url), &keyed_secrets, &http)
            .await
            .unwrap_err();
    assert_eq!(err_code, ProviderErrorCode::AuthRequired);

    // Boidu: 429 -> RateLimited with Retry-After
    let (rl_code, rl_msg) =
        boidu::search(&make_q("rate-limit"), 5.0, Some(&base_url), &empty_secrets, &http)
            .await
            .unwrap_err();
    assert_eq!(rl_code, ProviderErrorCode::RateLimited);
    assert!(rl_msg.contains("12s"));

    // Unison: primary 502 falls back to unison.boidu.dev endpoint and parses { data: { format, lyrics } }
    let (u_hits, _) = unison::search_with_endpoints(
        &make_q("ok"),
        5.0,
        &format!("{base_url}/primary-fail/lyrics"),
        &format!("{base_url}/fallback-ok/lyrics"),
        &http,
    )
    .await
    .unwrap();
    assert_eq!(u_hits.len(), 1);
    assert!(u_hits[0].raw_lyrics.contains("Unison fallback hit"));

    // Unison: 503 LOOKUP_PENDING -> RateLimited with Retry-After
    let (pending_code, pending_msg) = unison::search_with_endpoints(
        &make_q("pending"),
        5.0,
        &format!("{base_url}/pending/lyrics"),
        &format!("{base_url}/fallback-ok/lyrics"),
        &http,
    )
    .await
    .unwrap_err();
    assert_eq!(pending_code, ProviderErrorCode::RateLimited);
    assert!(pending_msg.contains("LOOKUP_PENDING"));
    assert!(pending_msg.contains("4s"));

    // Unison: 429 parity -> RateLimited
    let (u429_code, u429_msg) = unison::search_with_endpoints(
        &make_q("ratelimit"),
        5.0,
        &format!("{base_url}/unison-429/lyrics"),
        &format!("{base_url}/fallback-ok/lyrics"),
        &http,
    )
    .await
    .unwrap_err();
    assert_eq!(u429_code, ProviderErrorCode::RateLimited);
    assert!(u429_msg.contains("9s"));

    // Anonymous apic-desktop token.get fetch path is deprecated/unsupported and does not hit network
    let dir = make_temp_dir("le4-mxm-auth");
    let app_state = Arc::new(AppState::initialize(dir.clone()));
    let (fetched, eff_settings, err_msg) = fetch_and_save_musixmatch_token(&app_state).await;
    assert!(!fetched);
    assert!(!eff_settings.has_musixmatch_token);
    let err_txt = err_msg.unwrap_or_default();
    assert!(err_txt.contains("deprecated") || err_txt.contains("unsupported"));
    assert!(err_txt.contains("Browser Sign-In"));

    app_state
        .secrets_store
        .set_musixmatch_session("250101validmxmtoken987654", "mxm-com-v1.0")
        .unwrap();
    let resolved = app_state.secrets_store.get_resolved();
    assert_eq!(
        resolved.musixmatch_token.as_deref(),
        Some("250101validmxmtoken987654")
    );
    assert_eq!(resolved.musixmatch_app_id.as_deref(), Some("mxm-com-v1.0"));
    app_state
        .secrets_store
        .delete_secret(SecretKeyName::MusixmatchToken)
        .unwrap();
    assert!(app_state.secrets_store.get_resolved().musixmatch_app_id.is_none());
    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn test_musixmatch_web_signing_decoy_and_search_offline() {
    use base64::Engine as _;

    // 1. Pure-Rust RFC 2104 HMAC-SHA256 & UTC YYYYMMDD determinism
    let mac = hmac_sha256(b"key", b"The quick brown fox jumps over the lazy dog");
    let hex: String = mac.iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(
        hex,
        "f7bc83f430538424b13298e6aa6fb143ef4d59a14946175997479dbc2d1a3cd8"
    );

    assert_eq!(utc_yyyymmdd_from_unix_secs(0), "19700101");
    assert_eq!(utc_yyyymmdd_from_unix_secs(1_704_067_200), "20240101");
    assert_eq!(utc_yyyymmdd_from_unix_secs(1_709_164_800), "20240229");
    assert_eq!(utc_yyyymmdd_from_unix_secs(1_709_251_200), "20240301");

    let unsigned = "https://www.musixmatch.com/ws/1.1/track.search?format=json&q_track=Test+Song&app_id=mxm-com-v1.0&usertoken=tok_1234567890123456";
    let signed1 = sign_musixmatch_url(unsigned, b"test-secret-key", "20261210").unwrap();
    let signed2 = sign_musixmatch_url(
        &format!("{unsigned}&signature=stale&signature_protocol=sha1"),
        b"test-secret-key",
        "20261210",
    )
    .unwrap();
    assert_eq!(signed1, signed2);
    assert!(signed1.contains("signature_protocol=sha256"));
    let parsed_signed = url::Url::parse(&signed1).unwrap();
    let sig_param = parsed_signed
        .query_pairs()
        .find(|(k, _)| k == "signature")
        .map(|(_, v)| v.into_owned())
        .unwrap();
    let expected_sig = base64::engine::general_purpose::STANDARD.encode(hmac_sha256(
        b"test-secret-key",
        format!("{unsigned}20261210").as_bytes(),
    ));
    assert_eq!(sig_param, expected_sig);

    // 2. _app / JS bundle key & app_version extraction (reversed base64 + Buffer.from)
    let key_v1 = "test-mxm-signing-key-v1";
    let key_v2 = "test-mxm-signing-key-v2-rotated";
    let rev_b64_v1: String = base64::engine::general_purpose::STANDARD
        .encode(key_v1.as_bytes())
        .chars()
        .rev()
        .collect();
    let rev_b64_v2: String = base64::engine::general_purpose::STANDARD
        .encode(key_v2.as_bytes())
        .chars()
        .rev()
        .collect();
    let make_chunk_js = |rev_b64: &str, ver: &str| {
        format!(
            r#"{{androidVersionCode:"2023050901",version:"{ver}"}};let u=i.Buffer.from("{rev_b64}".split("").reverse().join(""),"base64").toString();"#
        )
    };
    let (ext_key, ext_ver) = extract_signing_bundle_from_js(
        &make_chunk_js(&rev_b64_v1, "1.43.4"),
        "https://s.mxmcdn.net/mxm-com/prod/1.43.4/_next/static/chunks/app-cfg.js",
    )
    .unwrap();
    assert_eq!(ext_key, key_v1.as_bytes());
    assert_eq!(ext_ver, "1.43.4");

    // 3. Decoy track guard unit checks
    let q_other = ProviderSearchQuery {
        title: "Lady in Black".to_string(),
        artist: "Uriah Heep".to_string(),
        album: None,
        duration_sec: Some(284.0),
        query_text: None,
        artist_text: None,
        youtube_video_id: None,
        youtube_match_confidence: None,
    };
    assert!(musixmatch::is_decoy_track_response(
        Some(226_291_677),
        "NOKIA",
        "Drake",
        &q_other
    ));
    assert!(musixmatch::is_decoy_track_response(
        Some(999_999),
        "NOKIA",
        "Drake",
        &q_other
    ));

    // 4. Full offline loopback flow: bundle fetch, signed headers, decoy rejection, 10s duration + synced preference,
    //    non-fatal richsync 403, plain fallback, and 401 single key-refresh retry.
    let key_phase = Arc::new(std::sync::atomic::AtomicUsize::new(1));
    let key_phase_srv = Arc::clone(&key_phase);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let fixed_date = "20261210";
        for mut s in listener.incoming().take(32).flatten() {
            let mut buf = [0u8; 8192];
            let n = s.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]);
            let first_line = req.lines().next().unwrap_or("");
            let path = first_line.split_whitespace().nth(1).unwrap_or("/");
            let req_lower = req.to_ascii_lowercase();
            let phase = key_phase_srv.load(std::sync::atomic::Ordering::SeqCst);

            let (status_line, content_type, body) = if path == "/" {
                (
                    "HTTP/1.1 200 OK",
                    "text/html; charset=utf-8",
                    r#"<html><head><script src="/prod/1.43.4/_next/static/chunks/app-cfg.js"></script></head></html>"#.to_string(),
                )
            } else if path.contains("app-cfg.js") {
                let b64 = if phase == 1 {
                    &rev_b64_v1
                } else {
                    &rev_b64_v2
                };
                (
                    "HTTP/1.1 200 OK",
                    "application/javascript",
                    make_chunk_js(b64, if phase == 1 { "1.43.4" } else { "1.43.5" }),
                )
            } else if path.starts_with("/ws/1.1/") {
                assert!(
                    req_lower.contains("referer: https://www.musixmatch.com/"),
                    "missing Referer header in request: {req}"
                );
                assert!(
                    req_lower.contains("x-mxm-app-version:"),
                    "missing x-mxm-app-version header in request: {req}"
                );
                let full_req_url = format!("http://127.0.0.1:{port}{path}");
                let parsed_url = url::Url::parse(&full_req_url).unwrap();
                let got_sig = parsed_url
                    .query_pairs()
                    .find(|(k, _)| k == "signature")
                    .map(|(_, v)| v.into_owned())
                    .unwrap_or_default();
                let got_proto = parsed_url
                    .query_pairs()
                    .find(|(k, _)| k == "signature_protocol")
                    .map(|(_, v)| v.into_owned())
                    .unwrap_or_default();
                assert_eq!(got_proto, "sha256");

                let active_key = if phase == 1 {
                    key_v1.as_bytes()
                } else {
                    key_v2.as_bytes()
                };
                let expected_signed =
                    sign_musixmatch_url(&full_req_url, active_key, fixed_date).unwrap();
                let expected_sig = url::Url::parse(&expected_signed)
                    .unwrap()
                    .query_pairs()
                    .find(|(k, _)| k == "signature")
                    .map(|(_, v)| v.into_owned())
                    .unwrap();

                if got_sig != expected_sig {
                    (
                        "HTTP/1.1 401 Unauthorized",
                        "application/json",
                        r#"{"message":{"header":{"status_code":401}}}"#.to_string(),
                    )
                } else if path.contains("track.search") {
                    if path.contains("Decoy") {
                        (
                            "HTTP/1.1 200 OK",
                            "application/json",
                            r#"{"message":{"header":{"status_code":200},"body":{"track_list":[{"track":{"track_id":226291677,"track_name":"NOKIA","artist_name":"Drake","track_length":210,"has_subtitles":1,"has_lyrics":1}}]}}}"#.to_string(),
                        )
                    } else if path.contains("PlainOnly") {
                        (
                            "HTTP/1.1 200 OK",
                            "application/json",
                            r#"{"message":{"header":{"status_code":200},"body":{"track_list":[{"track":{"track_id":3002,"commontrack_id":4002,"track_name":"PlainOnly Track","artist_name":"Test Artist","track_length":180,"has_subtitles":0,"has_lyrics":1}}]}}}"#.to_string(),
                        )
                    } else {
                        (
                            "HTTP/1.1 200 OK",
                            "application/json",
                            r#"{"message":{"header":{"status_code":200},"body":{"track_list":[
                                {"track":{"track_id":226291677,"track_name":"NOKIA","artist_name":"Drake","track_length":180,"has_subtitles":1}},
                                {"track":{"track_id":1001,"commontrack_id":2001,"track_name":"Synced Hit","artist_name":"Test Artist","track_length":205,"has_subtitles":1,"has_richsync":0,"has_lyrics":1}},
                                {"track":{"track_id":1002,"commontrack_id":2002,"track_name":"Synced Hit","artist_name":"Test Artist","track_length":180,"has_subtitles":0,"has_lyrics":1}},
                                {"track":{"track_id":1003,"commontrack_id":2003,"track_name":"Synced Hit","artist_name":"Test Artist","track_length":188,"has_subtitles":1,"has_richsync":1,"has_lyrics":1}}
                            ]}}}"#.to_string(),
                        )
                    }
                } else if path.contains("track.richsync.get") {
                    (
                        "HTTP/1.1 403 Forbidden",
                        "application/json",
                        r#"{"message":{"header":{"status_code":403}}}"#.to_string(),
                    )
                } else if path.contains("track.subtitles.get") {
                    assert!(path.contains("track_id=1003"));
                    (
                        "HTTP/1.1 200 OK",
                        "application/json",
                        r#"{"message":{"header":{"status_code":200},"body":{"subtitle_list":[{"subtitle":{"subtitle_body":"[00:05.00]Synced line one\n[00:10.00]Synced line two"}}]}}}"#.to_string(),
                    )
                } else if path.contains("track.lyrics.get") {
                    assert!(path.contains("track_id=3002"));
                    (
                        "HTTP/1.1 200 OK",
                        "application/json",
                        r#"{"message":{"header":{"status_code":200},"body":{"lyrics":{"lyrics_body":"Plain line one\nPlain line two"}}}}"#.to_string(),
                    )
                } else {
                    ("HTTP/1.1 404 Not Found", "application/json", "{}".to_string())
                }
            } else {
                ("HTTP/1.1 404 Not Found", "text/plain", String::new())
            };

            let resp = format!(
                "{status_line}\r\nConnection: close\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = s.write_all(resp.as_bytes());
            let _ = s.flush();
        }
    });

    let origin = format!("http://127.0.0.1:{port}");
    let ws_base = format!("{origin}/ws/1.1");
    clear_signing_cache_for_origin(&origin).await;
    let http = ProviderHttpClient::new(Arc::new(NetworkBlockerService::from_env()));
    let secrets = crate::persistence::ResolvedSecrets {
        musixmatch_token: Some("250101validmxmtoken987654".to_string()),
        musixmatch_app_id: Some("mxm-com-v1.0".to_string()),
        ..Default::default()
    };

    // Case A: Decoy-only response returns AuthRequired error without emitting bogus lyrics
    let decoy_q = ProviderSearchQuery {
        title: "Decoy Song".to_string(),
        artist: "Real Artist".to_string(),
        album: None,
        duration_sec: Some(180.0),
        query_text: None,
        artist_text: None,
        youtube_video_id: None,
        youtube_match_confidence: None,
    };
    let (decoy_err, decoy_msg) = musixmatch::search_with_urls(
        &decoy_q,
        5.0,
        &secrets,
        &http,
        &origin,
        &ws_base,
        Some("20261210"),
    )
    .await
    .unwrap_err();
    assert_eq!(decoy_err, ProviderErrorCode::AuthRequired);
    assert!(decoy_msg.contains("NOKIA") || decoy_msg.contains("226291677"));

    // Case B: Ranked synced subtitle hit (+8s duration passes ~10s tolerance; richsync 403 is non-fatal)
    let sync_q = ProviderSearchQuery {
        title: "Synced Hit".to_string(),
        artist: "Test Artist".to_string(),
        album: None,
        duration_sec: Some(180.0),
        query_text: None,
        artist_text: None,
        youtube_video_id: None,
        youtube_match_confidence: None,
    };
    let (sync_hits, inst) = musixmatch::search_with_urls(
        &sync_q,
        5.0,
        &secrets,
        &http,
        &origin,
        &ws_base,
        Some("20261210"),
    )
    .await
    .unwrap();
    assert!(!inst);
    assert_eq!(sync_hits.len(), 1);
    assert_eq!(sync_hits[0].id, "musixmatch-sync:1003");
    assert_eq!(sync_hits[0].lyric_type, LyricType::Synced);
    assert!(sync_hits[0].raw_lyrics.contains("Synced line one"));

    // Case C: Plain lyrics fallback via track.lyrics.get
    let plain_q = ProviderSearchQuery {
        title: "PlainOnly Track".to_string(),
        artist: "Test Artist".to_string(),
        album: None,
        duration_sec: Some(180.0),
        query_text: None,
        artist_text: None,
        youtube_video_id: None,
        youtube_match_confidence: None,
    };
    let (plain_hits, _) = musixmatch::search_with_urls(
        &plain_q,
        5.0,
        &secrets,
        &http,
        &origin,
        &ws_base,
        Some("20261210"),
    )
    .await
    .unwrap();
    assert_eq!(plain_hits.len(), 1);
    assert_eq!(plain_hits[0].id, "musixmatch-plain:3002");
    assert_eq!(plain_hits[0].lyric_type, LyricType::Plain);
    assert!(plain_hits[0].raw_lyrics.contains("Plain line two"));

    // Case D: Key rotation causes 401 -> refreshes key once from JS bundle and succeeds on retry
    key_phase.store(2, std::sync::atomic::Ordering::SeqCst);
    let (rot_hits, _) = musixmatch::search_with_urls(
        &plain_q,
        5.0,
        &secrets,
        &http,
        &origin,
        &ws_base,
        Some("20261210"),
    )
    .await
    .unwrap();
    assert_eq!(rot_hits.len(), 1);

    // Expired >6h cache re-fetches cleanly on next request
    seed_expired_signing_cache_for_test(
        &origin,
        key_v1.as_bytes(),
        "1.43.4",
        std::time::Duration::from_secs(6 * 3600 + 60),
    )
    .await;
    let (ttl_hits, _) = musixmatch::search_with_urls(
        &plain_q,
        5.0,
        &secrets,
        &http,
        &origin,
        &ws_base,
        Some("20261210"),
    )
    .await
    .unwrap();
    assert_eq!(ttl_hits.len(), 1);
}

#[test]
fn test_webview_popup_url_scheme_policy() {
    let https_oauth = url::Url::parse("https://accounts.google.com/o/oauth2/v2/auth?client_id=abc").unwrap();
    let http_url = url::Url::parse("http://example.com/login").unwrap();
    let file_url = url::Url::parse("file:///C:/Windows/win.ini").unwrap();
    let js_url = url::Url::parse("javascript:alert(1)").unwrap();
    let blank_url = url::Url::parse("about:blank").unwrap();

    assert!(should_allow_popup_url(&https_oauth));
    assert!(!should_allow_popup_url(&http_url));
    assert!(!should_allow_popup_url(&file_url));
    assert!(!should_allow_popup_url(&js_url));
    assert!(!should_allow_popup_url(&blank_url));
}

// ---------------------------------------------------------------------------
// Provider diagnostics: offline loopback harness
// ---------------------------------------------------------------------------

static PROVIDER_ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Serializes every test that mutates provider endpoint env overrides and removes them again,
/// so parallel Rust test threads never observe another test's loopback URLs.
struct ProviderTestEnv {
    _guard: std::sync::MutexGuard<'static, ()>,
    keys: Vec<String>,
}

impl ProviderTestEnv {
    fn new() -> Self {
        let guard = PROVIDER_ENV_LOCK
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        Self {
            _guard: guard,
            keys: Vec::new(),
        }
    }

    fn set(&mut self, key: &str, value: &str) {
        std::env::set_var(key, value);
        self.keys.push(key.to_string());
    }
}

impl Drop for ProviderTestEnv {
    fn drop(&mut self) {
        for key in &self.keys {
            std::env::remove_var(key);
        }
    }
}

struct LoopbackServer {
    base_url: String,
    requests: Arc<std::sync::Mutex<Vec<String>>>,
}

impl LoopbackServer {
    fn requests(&self) -> Vec<String> {
        self.requests
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    fn hits(&self) -> usize {
        self.requests().len()
    }

    fn request_lines(&self, path_needle: &str) -> Vec<String> {
        self.requests()
            .into_iter()
            .filter(|req| req.lines().next().unwrap_or("").contains(path_needle))
            .collect()
    }
}

fn read_http_request(stream: &mut TcpStream) -> String {
    let mut buf: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                buf.extend_from_slice(&chunk[..n]);
                if let Some(header_end) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
                    let content_len = head
                        .lines()
                        .find_map(|line| {
                            let (name, value) = line.split_once(':')?;
                            if name.trim().eq_ignore_ascii_case("content-length") {
                                value.trim().parse::<usize>().ok()
                            } else {
                                None
                            }
                        })
                        .unwrap_or(0);
                    if buf.len() >= header_end + 4 + content_len {
                        break;
                    }
                }
            }
            Err(_) => break,
        }
    }
    String::from_utf8_lossy(&buf).to_string()
}

fn spawn_loopback<F>(max_requests: usize, responder: F) -> LoopbackServer
where
    F: Fn(&str) -> (u16, String) + Send + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let requests = Arc::new(std::sync::Mutex::new(Vec::new()));
    let recorded = requests.clone();

    std::thread::spawn(move || {
        for stream in listener.incoming().take(max_requests) {
            let Ok(mut socket) = stream else {
                continue;
            };
            let request = read_http_request(&mut socket);
            if request.is_empty() {
                continue;
            }
            recorded
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .push(request.clone());

            let (status, body) = responder(&request);
            let reason = match status {
                200 => "OK",
                401 => "Unauthorized",
                404 => "Not Found",
                429 => "Too Many Requests",
                500 => "Internal Server Error",
                503 => "Service Unavailable",
                _ => "Status",
            };
            let response = format!(
                "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = socket.write_all(response.as_bytes());
            let _ = socket.flush();
        }
    });

    LoopbackServer {
        base_url: format!("http://127.0.0.1:{port}"),
        requests,
    }
}

fn reserve_closed_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    port
}

fn offline_query(title: &str, artist: &str, duration_sec: Option<f64>) -> ProviderSearchQuery {
    ProviderSearchQuery {
        title: title.to_string(),
        artist: artist.to_string(),
        album: None,
        duration_sec,
        query_text: None,
        artist_text: None,
        youtube_video_id: None,
        youtube_match_confidence: None,
    }
}

fn build_krc1_payload(krc_text: &str) -> Vec<u8> {
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(krc_text.as_bytes()).unwrap();
    let compressed = encoder.finish().unwrap();
    const KRC_XOR_KEY: [u8; 16] = [
        0x40, 0x47, 0x61, 0x77, 0x5e, 0x32, 0x74, 0x47, 0x51, 0x36, 0x31, 0x2d, 0xce, 0xd2, 0x6e,
        0x69,
    ];
    let mut out = b"krc1".to_vec();
    for (i, byte) in compressed.iter().enumerate() {
        out.push(byte ^ KRC_XOR_KEY[i & 15]);
    }
    out
}

fn kugou_download_json(content_bytes: &[u8], contenttype: u32) -> String {
    format!(
        r#"{{"content":"{}","contenttype":{contenttype}}}"#,
        base64::engine::general_purpose::STANDARD.encode(content_bytes)
    )
}

const KUGOU_LANGUAGE_BLOCK: &str = r#"{"content":[{"type":1,"lyricContent":[["Hola"],["Linea dos"]]},{"type":0,"lyricContent":[["hii"],[""]]}]}"#;

fn kugou_krc_text_with_language() -> String {
    format!(
        "[1000,500]<0,200,0>Hi\n[5000,500]Plain line\n[language:{}]",
        base64::engine::general_purpose::STANDARD.encode(KUGOU_LANGUAGE_BLOCK)
    )
}

fn layer_raw_lyrics<'a>(
    candidate: &'a crate::types::ProviderSearchCandidate,
    layer_id: &str,
) -> Option<&'a str> {
    candidate
        .layers
        .as_ref()?
        .iter()
        .find(|layer| layer.id == layer_id)
        .map(|layer| layer.raw_lyrics.as_str())
}

#[tokio::test]
async fn test_qqmusic_connect_failure_fast_fails_without_fallback_requests() {
    let mut env = ProviderTestEnv::new();
    let dead_port = reserve_closed_port();
    let fallback = spawn_loopback(8, |_req| (200, "{}".to_string()));

    env.set(
        "LRC_EMBEDDER_TEST_QQMUSIC_URL",
        &format!("http://127.0.0.1:{dead_port}/cgi-bin/musicu.fcg"),
    );
    env.set(
        "LRC_EMBEDDER_TEST_QQMUSIC_FALLBACK_URL",
        &format!("{}/cgi-bin/musicu.fcg", fallback.base_url),
    );
    env.set(
        "LRC_EMBEDDER_TEST_QQMUSIC_SMARTBOX_URL",
        &format!("{}/soso/fcgi-bin/smartbox_new.fcg", fallback.base_url),
    );
    env.set(
        "LRC_EMBEDDER_TEST_QQMUSIC_PLAY_SONG_URL",
        &format!("{}/soso/fcgi-bin/fcg_play_single_song.fcg", fallback.base_url),
    );
    env.set(
        "LRC_EMBEDDER_TEST_QQMUSIC_LYRIC_URL",
        &format!("{}/lyric/fcgi-bin/fcg_query_lyric_new.fcg", fallback.base_url),
    );

    let http = ProviderHttpClient::new(Arc::new(NetworkBlockerService::from_env()));
    let result = qqmusic::search(
        &offline_query("Set Fire to the Rain", "Adele", Some(242.0)),
        5.0,
        &http,
    )
    .await;

    let (code, _message) = result.expect_err("a connect failure must surface as an error, not 0 hits");
    assert_eq!(code, ProviderErrorCode::RegionBlocked);
    assert_eq!(
        fallback.hits(),
        0,
        "secondary QQ Music endpoints must never be contacted after a connect failure"
    );
}

#[tokio::test]
async fn test_netease_connect_failure_fast_fails_without_fallback_requests() {
    let mut env = ProviderTestEnv::new();
    let dead_port = reserve_closed_port();
    let fallback = spawn_loopback(8, |_req| (200, "{}".to_string()));

    env.set(
        "LRC_EMBEDDER_TEST_NETEASE_SEARCH_URL",
        &format!("http://127.0.0.1:{dead_port}/eapi/cloudsearch/pc"),
    );
    env.set(
        "LRC_EMBEDDER_TEST_NETEASE_LYRIC_URL",
        &format!("http://127.0.0.1:{dead_port}/eapi/song/lyric/v1"),
    );
    env.set(
        "LRC_EMBEDDER_TEST_NETEASE_FALLBACK_SEARCH_URL",
        &format!("{}/api/search/get", fallback.base_url),
    );
    env.set(
        "LRC_EMBEDDER_TEST_NETEASE_FALLBACK_LYRIC_URL",
        &format!("{}/api/song/lyric", fallback.base_url),
    );

    let http = ProviderHttpClient::new(Arc::new(NetworkBlockerService::from_env()));
    let result = netease::search(
        &offline_query("Set Fire to the Rain", "Adele", Some(242.0)),
        5.0,
        &ResolvedSecrets::default(),
        &http,
    )
    .await;

    let (code, _message) = result.expect_err("a connect failure must surface as an error");
    assert_eq!(code, ProviderErrorCode::RegionBlocked);
    assert_eq!(
        fallback.hits(),
        0,
        "music.163.com fallbacks must never be contacted after a connect failure"
    );
}

#[tokio::test]
async fn test_lyricsplus_mirror_failover_album_retry_and_kpoe_parsing() {
    let mut env = ProviderTestEnv::new();
    let http = ProviderHttpClient::new(Arc::new(NetworkBlockerService::from_env()));

    const KPOE_WORD_BODY: &str = r#"{"metadata":{"title":"Set Fire to the Rain","artist":"Adele","totalDuration":"4:02.000"},"lyrics":[{"time":1000,"text":"Hello","syllabus":[{"text":"Hel","time":1000},{"text":"lo","time":1200}],"transliteration":{"text":"Hello"}},{"time":5000,"text":"你好","syllabus":[{"text":"你","time":5000},{"text":"好","time":5400}],"transliteration":{"syllabus":[{"text":"ni","time":5000},{"text":"hao","time":5400}]}}]}"#;

    // 1. Mirror failover: first mirror 500s, second mirror serves the word-timed KPOE payload.
    let failing = spawn_loopback(6, |_req| (500, r#"{"error":"boom"}"#.to_string()));
    let good = spawn_loopback(6, |_req| (200, KPOE_WORD_BODY.to_string()));
    env.set(
        "LRC_EMBEDDER_TEST_LYRICSPLUS_URL",
        &format!("{},{}", failing.base_url, good.base_url),
    );

    let (candidates, _) = lyricsplus::search(
        &offline_query("Set Fire to the Rain", "Adele", Some(242.0)),
        5.0,
        &http,
    )
    .await
    .unwrap();
    assert_eq!(candidates.len(), 1);
    assert_eq!(failing.hits(), 1);
    assert_eq!(good.hits(), 1);

    let cand = &candidates[0];
    assert_eq!(cand.lyric_type, LyricType::Word);
    assert!((cand.duration_sec.unwrap() - 242.0).abs() < 0.01);

    let roma = layer_raw_lyrics(cand, "romanization").expect("romanization layer");
    assert!(
        roma.contains("[00:05.00]<00:05.00>ni<00:05.40>hao"),
        "KPOE syllabus transliteration must be kept: {roma}"
    );
    assert!(
        !roma.contains("Hello"),
        "transliteration echoing the original line must be dropped: {roma}"
    );

    // 2. JSON 404 with album retries album-less against the same responding mirror only.
    let mirror404 = spawn_loopback(6, |req| {
        if req.contains("album=") {
            (404, r#"{"error":"not found"}"#.to_string())
        } else {
            (200, KPOE_WORD_BODY.to_string())
        }
    });
    let untouched = spawn_loopback(6, |_req| (200, KPOE_WORD_BODY.to_string()));
    env.set(
        "LRC_EMBEDDER_TEST_LYRICSPLUS_URL",
        &format!("{},{}", mirror404.base_url, untouched.base_url),
    );

    let mut album_query = offline_query("Set Fire to the Rain", "Adele", Some(242.0));
    album_query.album = Some("21".to_string());
    let (album_candidates, _) = lyricsplus::search(&album_query, 5.0, &http).await.unwrap();
    assert_eq!(album_candidates.len(), 1);
    assert_eq!(mirror404.hits(), 2, "album-less retry must reuse the same mirror");
    assert_eq!(untouched.hits(), 0, "no other mirror may be contacted after a JSON 404");

    // 3. Numeric totalDuration (milliseconds) parses to seconds.
    let numeric = spawn_loopback(4, |_req| {
        (
            200,
            r#"{"metadata":{"title":"Set Fire to the Rain","artist":"Adele","totalDuration":242000},"lyrics":[{"time":1000,"text":"Hello"}]}"#
                .to_string(),
        )
    });
    env.set("LRC_EMBEDDER_TEST_LYRICSPLUS_URL", &numeric.base_url);
    let (numeric_candidates, _) = lyricsplus::search(
        &offline_query("Set Fire to the Rain", "Adele", None),
        5.0,
        &http,
    )
    .await
    .unwrap();
    assert_eq!(numeric_candidates.len(), 1);
    assert!((numeric_candidates[0].duration_sec.unwrap() - 242.0).abs() < 0.01);
    assert_eq!(numeric_candidates[0].lyric_type, LyricType::Synced);
}

#[tokio::test]
async fn test_kugou_keyword_two_pass_language_and_fallbacks() {
    let mut env = ProviderTestEnv::new();
    let http = ProviderHttpClient::new(Arc::new(NetworkBlockerService::from_env()));
    let query = offline_query("Set Fire to the Rain", "Adele", Some(242.0));

    // 1. Keyword formatting + encrypted KRC download with a language block.
    let krc_text = kugou_krc_text_with_language();
    let krc_payload = build_krc1_payload(&krc_text);
    let primary = spawn_loopback(8, move |req| {
        let line = req.lines().next().unwrap_or("");
        if line.contains("/download") {
            (200, kugou_download_json(&krc_payload, 1))
        } else {
            (
                200,
                r#"{"candidates":[{"id":"387628790","accesskey":"AK1","song":"Set Fire to the Rain","singer":"Adele","duration":242000}]}"#
                    .to_string(),
            )
        }
    });
    env.set(
        "LRC_EMBEDDER_TEST_KUGOU_SEARCH_URL",
        &format!("{}/search", primary.base_url),
    );
    env.set(
        "LRC_EMBEDDER_TEST_KUGOU_DOWNLOAD_URL",
        &format!("{}/download", primary.base_url),
    );
    env.set(
        "LRC_EMBEDDER_TEST_KUGOU_COMPLEXSEARCH_URL",
        &format!("{}/complexsearch", primary.base_url),
    );
    env.set(
        "LRC_EMBEDDER_TEST_KUGOU_KRCS_URL",
        &format!("{}/krcs", primary.base_url),
    );

    let (candidates, _) = kugou::search(&query, 5.0, &http).await.unwrap();
    assert_eq!(candidates.len(), 1);
    assert_eq!(candidates[0].lyric_type, LyricType::Word);

    let search_requests = primary.request_lines("/search?");
    assert_eq!(search_requests.len(), 1, "no duration-less retry when hits exist");
    assert!(
        search_requests[0].contains("keyword=Adele%20-%20Set%20Fire%20to%20the%20Rain"),
        "keyword must be \"Artist - Title\": {}",
        search_requests[0]
    );
    assert!(search_requests[0].contains("duration=242000"));

    let translation =
        layer_raw_lyrics(&candidates[0], "translation").expect("translation layer");
    assert!(
        translation.contains("[00:01.00]Hola") && translation.contains("[00:05.00]Linea dos"),
        "translation rows must inherit real line timestamps: {translation}"
    );

    // 2. Two-pass parser: plain-text rows still feed line_times, empty romanization rows are skipped.
    let (primary_raw, trans_raw, roma_raw, line_times) =
        kugou::parse_kugou_krc_text(&krc_text);
    assert_eq!(line_times, vec![1000, 5000]);
    assert!(primary_raw.contains("[00:01.00]<00:01.00>Hi"));
    assert!(primary_raw.contains("[00:05.00]Plain line"));
    assert!(trans_raw.unwrap().contains("[00:05.00]Linea dos"));
    let roma_raw = roma_raw.unwrap();
    assert!(roma_raw.contains("[00:01.00]hii"));
    assert!(!roma_raw.contains("[00:05.00]"), "empty romanization rows must be skipped");

    // 3. contenttype == 2 plain payload with fmt=lrc fallback after an empty fmt=krc body.
    let lrc_server = spawn_loopback(8, |req| {
        let line = req.lines().next().unwrap_or("");
        if line.contains("fmt=krc") {
            (200, r#"{"content":"","contenttype":2}"#.to_string())
        } else if line.contains("fmt=lrc") {
            (
                200,
                kugou_download_json(b"[00:01.00]Lrc line\n[00:05.00]Second lrc line", 2),
            )
        } else {
            (
                200,
                r#"{"candidates":[{"id":"42","accesskey":"AK2","song":"Set Fire to the Rain","singer":"Adele","duration":242000}]}"#
                    .to_string(),
            )
        }
    });
    env.set(
        "LRC_EMBEDDER_TEST_KUGOU_SEARCH_URL",
        &format!("{}/search", lrc_server.base_url),
    );
    env.set(
        "LRC_EMBEDDER_TEST_KUGOU_DOWNLOAD_URL",
        &format!("{}/download", lrc_server.base_url),
    );

    let (lrc_candidates, _) = kugou::search(&query, 5.0, &http).await.unwrap();
    assert_eq!(lrc_candidates.len(), 1);
    assert_eq!(lrc_candidates[0].lyric_type, LyricType::Synced);
    assert!(lrc_candidates[0].raw_lyrics.contains("[00:01.00]Lrc line"));
    assert_eq!(lrc_server.request_lines("fmt=krc").len(), 1);
    assert_eq!(lrc_server.request_lines("fmt=lrc").len(), 1);

    // 4. Empty keyword search -> duration-less retry -> signed complexsearch -> FileHash -> krcs.
    let krc_payload_two = build_krc1_payload(&krc_text);
    let fallback_server = spawn_loopback(16, move |req| {
        let line = req.lines().next().unwrap_or("");
        if line.contains("/complexsearch") {
            (
                200,
                r#"{"data":{"lists":[{"FileHash":"HASH1","SongName":"Set Fire to the Rain","SingerName":"Adele","Duration":242000}]}}"#
                    .to_string(),
            )
        } else if line.contains("/krcs") {
            (
                200,
                r#"{"candidates":[{"id":"387628790","accesskey":"AK1","song":"Set Fire to the Rain","singer":"Adele","duration":242000}]}"#
                    .to_string(),
            )
        } else if line.contains("/download") {
            (200, kugou_download_json(&krc_payload_two, 1))
        } else {
            (200, r#"{"candidates":[]}"#.to_string())
        }
    });
    env.set(
        "LRC_EMBEDDER_TEST_KUGOU_SEARCH_URL",
        &format!("{}/search", fallback_server.base_url),
    );
    env.set(
        "LRC_EMBEDDER_TEST_KUGOU_DOWNLOAD_URL",
        &format!("{}/download", fallback_server.base_url),
    );
    env.set(
        "LRC_EMBEDDER_TEST_KUGOU_COMPLEXSEARCH_URL",
        &format!("{}/complexsearch", fallback_server.base_url),
    );
    env.set(
        "LRC_EMBEDDER_TEST_KUGOU_KRCS_URL",
        &format!("{}/krcs", fallback_server.base_url),
    );

    let (fallback_candidates, _) = kugou::search(&query, 5.0, &http).await.unwrap();
    assert_eq!(fallback_candidates.len(), 1);
    assert_eq!(fallback_candidates[0].lyric_type, LyricType::Word);
    assert_eq!(
        fallback_server.request_lines("/search?").len(),
        2,
        "duration-less retry must run once before the complexsearch fallback"
    );
    assert_eq!(fallback_server.request_lines("/complexsearch").len(), 1);
    assert_eq!(fallback_server.request_lines("/krcs").len(), 1);
    assert!(fallback_server
        .request_lines("/complexsearch")[0]
        .contains("signature="));
}

#[tokio::test]
async fn test_ytmusic_browse_id_android_synced_and_web_remix_fallback() {
    let mut env = ProviderTestEnv::new();
    let http = ProviderHttpClient::new(Arc::new(NetworkBlockerService::from_env()));
    let secrets = ResolvedSecrets::default();

    const NEXT_JSON: &str = r#"{"contents":{"tabs":[{"tabRenderer":{"title":"Lyrics","endpoint":{"browseEndpoint":{"browseId":"MPLYt_IRSjexVmMMl-5"}}}}]}}"#;
    const ANDROID_TIMED_JSON: &str = r#"{"contents":{"elementRenderer":{"newElement":{"type":{"componentType":{"model":{"timedLyricsData":[{"cueRange":{"startTimeMilliseconds":"1000"},"lyricLine":"First"},{"cueRange":{"startTimeMilliseconds":5000},"lyricLine":"Second"}]}}}}}}}"#;
    const WEB_PLAIN_JSON: &str = r#"{"contents":{"sectionListRenderer":{"contents":[{"musicDescriptionShelfRenderer":{"description":{"runs":[{"text":"Plain "},{"text":"lyrics here"}]}}}]}}}"#;

    // browseId detection: MPLY prefix wins, plain-string and runs-based titles both work.
    let next_val: serde_json::Value = serde_json::from_str(NEXT_JSON).unwrap();
    assert_eq!(
        ytmusic_innertube::find_lyrics_browse_id(&next_val).as_deref(),
        Some("MPLYt_IRSjexVmMMl-5")
    );
    let runs_val = serde_json::json!({
        "tabRenderer": {
            "title": { "runs": [{ "text": "Lyrics" }] },
            "endpoint": { "browseEndpoint": { "browseId": "MPLYruns0001" } }
        }
    });
    assert_eq!(
        ytmusic_innertube::find_lyrics_browse_id(&runs_val).as_deref(),
        Some("MPLYruns0001")
    );

    let mut query = offline_query("Set Fire to the Rain", "Adele", Some(242.0));
    query.youtube_video_id = Some("a2giXO6eyuI".to_string());

    // 1. ANDROID_MUSIC timed lyrics (string + integer milliseconds) -> Synced, no WEB_REMIX browse.
    let synced_server = spawn_loopback(12, |req| {
        let line = req.lines().next().unwrap_or("");
        if line.contains("/youtubei/v1/next") {
            (200, NEXT_JSON.to_string())
        } else if req.contains("ANDROID_MUSIC") {
            (200, ANDROID_TIMED_JSON.to_string())
        } else {
            (200, WEB_PLAIN_JSON.to_string())
        }
    });
    env.set("LRC_EMBEDDER_TEST_YTMUSIC_URL", &synced_server.base_url);

    let (synced_candidates, _) = ytmusic_innertube::search_lyrics(&query, 5.0, &secrets, &http)
        .await
        .unwrap();
    assert_eq!(synced_candidates.len(), 1);
    assert_eq!(synced_candidates[0].lyric_type, LyricType::Synced);
    assert!(synced_candidates[0].raw_lyrics.contains("[00:01.00]First"));
    assert!(synced_candidates[0].raw_lyrics.contains("[00:05.00]Second"));

    let browse_requests = synced_server.request_lines("/youtubei/v1/browse");
    assert_eq!(browse_requests.len(), 1);
    assert!(browse_requests[0].contains("ANDROID_MUSIC"));

    // 2. ANDROID_MUSIC LOGIN_REQUIRED -> WEB_REMIX plain fallback concatenating every run.
    let login_server = spawn_loopback(12, |req| {
        let line = req.lines().next().unwrap_or("");
        if line.contains("/youtubei/v1/next") {
            (200, NEXT_JSON.to_string())
        } else if req.contains("ANDROID_MUSIC") {
            (
                200,
                r#"{"error":{"code":401,"message":"Unauthorized","status":"LOGIN_REQUIRED"}}"#
                    .to_string(),
            )
        } else {
            (200, WEB_PLAIN_JSON.to_string())
        }
    });
    env.set("LRC_EMBEDDER_TEST_YTMUSIC_URL", &login_server.base_url);

    let (plain_candidates, _) = ytmusic_innertube::search_lyrics(&query, 5.0, &secrets, &http)
        .await
        .unwrap();
    assert_eq!(plain_candidates.len(), 1);
    assert_eq!(plain_candidates[0].lyric_type, LyricType::Plain);
    assert!(plain_candidates[0].raw_lyrics.contains("Plain lyrics here"));
    assert_eq!(login_server.request_lines("/youtubei/v1/browse").len(), 2);

    // 3. Video search uses the raw "==" params, a full browser UA, and propagates errors.
    let search_server = spawn_loopback(6, |_req| {
        (
            200,
            r#"{"contents":{"musicShelfRenderer":{"contents":[{"musicResponsiveListItemRenderer":{"playlistItemData":{"videoId":"a2giXO6eyuI"},"flexColumns":[{"musicResponsiveListItemFlexColumnRenderer":{"text":{"runs":[{"text":"Set Fire to the Rain"}]}}},{"musicResponsiveListItemFlexColumnRenderer":{"text":{"runs":[{"text":"Adele"},{"text":" • "},{"text":"4:02"}]}}}]}}]}}}"#
                .to_string(),
        )
    });
    env.set("LRC_EMBEDDER_TEST_YTMUSIC_URL", &search_server.base_url);

    let (video_candidates, _) =
        ytmusic_innertube::search_videos(&offline_query("Set Fire to the Rain", "Adele", None), 5.0, &secrets, &http)
            .await
            .unwrap();
    assert_eq!(video_candidates.len(), 1);
    assert_eq!(video_candidates[0].video_id.as_deref(), Some("a2giXO6eyuI"));
    let search_request = search_server.requests()[0].clone();
    assert!(
        search_request.contains("\"params\":\"EgWKAQIIAWoKEAMQBBAJEAoQBQ==\""),
        "search params must stay raw: {search_request}"
    );
    assert!(
        search_request
            .to_ascii_lowercase()
            .contains("user-agent: mozilla/5.0 (windows nt 10.0"),
        "a full browser User-Agent must be sent"
    );

    let dead_port = reserve_closed_port();
    env.set(
        "LRC_EMBEDDER_TEST_YTMUSIC_URL",
        &format!("http://127.0.0.1:{dead_port}"),
    );
    let err = ytmusic_innertube::search_videos(
        &offline_query("Set Fire to the Rain", "Adele", None),
        5.0,
        &secrets,
        &http,
    )
    .await
    .expect_err("video search transport failures must propagate");
    assert!(matches!(
        err.0,
        ProviderErrorCode::Network | ProviderErrorCode::Timeout
    ));
}

#[tokio::test]
async fn test_ytmusic_timed_lyrics_are_requested_without_sign_in_cookies() {
    let mut env = ProviderTestEnv::new();
    let http = ProviderHttpClient::new(Arc::new(NetworkBlockerService::from_env()));
    let secrets = ResolvedSecrets {
        yt_music_cookies: Some("SAPISID=abc123; SID=def456".to_string()),
        ..ResolvedSecrets::default()
    };
    // Refuses a signed-in mobile request with HTTP 400, as YouTube Music is reported to.
    let server = spawn_loopback(8, |req| {
        let line = req.lines().next().unwrap_or("");
        let signed_in = req.to_ascii_lowercase().contains("\ncookie:");
        if line.contains("/youtubei/v1/next") {
            (
                200,
                r#"{"tab":{"title":"Lyrics","endpoint":{"browseEndpoint":{"browseId":"MPLYt_x"}}}}"#
                    .to_string(),
            )
        } else if req.contains("ANDROID_MUSIC") && signed_in {
            (400, r#"{"error":{"code":400,"status":"INVALID_ARGUMENT"}}"#.to_string())
        } else {
            (
                200,
                r#"{"timedLyricsData":[{"cueRange":{"startTimeMilliseconds":"1000"},"lyricLine":"First"},{"lyricLine":"\u266a"},{"cueRange":{"startTimeMilliseconds":"5000"},"lyricLine":"Second"}]}"#
                    .to_string(),
            )
        }
    });
    env.set("LRC_EMBEDDER_TEST_YTMUSIC_URL", &server.base_url);
    let mut query = offline_query("Set Fire to the Rain", "Adele", Some(242.0));
    query.youtube_video_id = Some("a2giXO6eyuI".to_string());

    let (candidates, _) = ytmusic_innertube::search_lyrics(&query, 5.0, &secrets, &http)
        .await
        .unwrap();

    assert_eq!(candidates.len(), 1);
    assert_eq!(candidates[0].lyric_type, LyricType::Synced);
    // The untimed gap line is dropped rather than being placed at 00:00.
    assert_eq!(candidates[0].raw_lyrics, "[00:01.00]First\n[00:05.00]Second");

    // Words without a time are never given an invented one.
    let partly_timed = serde_json::json!({
        "timedLyricsData": [
            { "cueRange": { "startTimeMilliseconds": "1000" }, "lyricLine": "First" },
            { "lyricLine": "No time for this one" }
        ]
    });
    assert_eq!(ytmusic_innertube::find_timed_lyrics(&partly_timed), None);
}

#[tokio::test]
async fn test_orchestrator_suppression_neutral_skip_and_query_safety() {
    let mut env = ProviderTestEnv::new();
    let http = ProviderHttpClient::new(Arc::new(NetworkBlockerService::from_env()));
    let query = offline_query("Set Fire to the Rain", "Adele", Some(242.0));

    // 1. YtmusicSearch stays suppressed in normal runs even when enabled in saved settings.
    let kugou_payload = build_krc1_payload("[1000,500]<0,200,0>Hi");
    let kugou_server = spawn_loopback(8, move |req| {
        let line = req.lines().next().unwrap_or("");
        if line.contains("/download") {
            (200, kugou_download_json(&kugou_payload, 1))
        } else {
            (
                200,
                r#"{"candidates":[{"id":"387628790","accesskey":"AK1","song":"Set Fire to the Rain","singer":"Adele","duration":242000}]}"#
                    .to_string(),
            )
        }
    });
    let ytm_server = spawn_loopback(8, |_req| (200, "{}".to_string()));
    env.set(
        "LRC_EMBEDDER_TEST_KUGOU_SEARCH_URL",
        &format!("{}/search", kugou_server.base_url),
    );
    env.set(
        "LRC_EMBEDDER_TEST_KUGOU_DOWNLOAD_URL",
        &format!("{}/download", kugou_server.base_url),
    );
    env.set("LRC_EMBEDDER_TEST_YTMUSIC_URL", &ytm_server.base_url);

    let mut settings = create_default_settings();
    settings.providers = vec![
        ProviderConfig {
            id: ProviderId::YtmusicSearch,
            enabled: true,
            priority: 1,
        },
        ProviderConfig {
            id: ProviderId::Kugou,
            enabled: true,
            priority: 2,
        },
    ];
    let tolerance = settings.duration_tolerance_sec;

    let cache_dir = make_temp_dir("orchestrator-cache");
    let cache = LyricsSearchCache::new(&cache_dir);
    let response = search_track_with_priority(
        OrchestratorConfig {
            track_id: "track-1".to_string(),
            file_path: None,
            query: query.clone(),
            settings: settings.clone(),
            secrets: ResolvedSecrets::default(),
            bypass_cache: false,
            cancel_flag: Arc::new(AtomicBool::new(false)),
            hold_synced_for_word: false,
            blocked_fingerprints: HashSet::new(),
            only_providers: None,
        },
        &cache,
        &http,
        |_| {},
    )
    .await;

    assert!(
        response
            .results
            .iter()
            .all(|r| r.provider != ProviderId::YtmusicSearch),
        "ytmusic-search must not be dispatched in normal runs"
    );
    assert_eq!(ytm_server.hits(), 0);
    assert!(!response.merged_candidates.is_empty());
    assert!(response
        .merged_candidates
        .iter()
        .all(|c| c.provider != ProviderId::YtmusicSearch && c.lyric_type != LyricType::Empty));

    // 2. Unauthenticated Musixmatch short-circuits before dispatch and before any cache write.
    let mut mxm_settings = create_default_settings();
    mxm_settings.providers = vec![ProviderConfig {
        id: ProviderId::Musixmatch,
        enabled: true,
        priority: 1,
    }];
    let mxm_cache = LyricsSearchCache::new(&make_temp_dir("orchestrator-mxm"));
    let mxm_response = search_track_with_priority(
        OrchestratorConfig {
            track_id: "track-2".to_string(),
            file_path: None,
            query: query.clone(),
            settings: mxm_settings.clone(),
            secrets: ResolvedSecrets::default(),
            bypass_cache: false,
            cancel_flag: Arc::new(AtomicBool::new(false)),
            hold_synced_for_word: false,
            blocked_fingerprints: HashSet::new(),
            only_providers: None,
        },
        &mxm_cache,
        &http,
        |_| {},
    )
    .await;

    assert_eq!(mxm_response.results.len(), 1);
    let mxm = &mxm_response.results[0];
    assert!(mxm.ok);
    assert!(mxm.candidates.is_empty());
    assert_eq!(mxm.skipped_reason.as_deref(), Some("token_required"));
    assert!(mxm.error_code.is_none());
    let mxm_key = build_search_cache_key(
        ProviderId::Musixmatch,
        &query,
        mxm_settings.duration_tolerance_sec,
        false,
    );
    assert!(mxm_cache.get(&mxm_key).is_none(), "skipped states must never be cached");

    // 3. Explicit single-provider retry still reports AuthRequired.
    let explicit = run_single_provider(
        ProviderId::Musixmatch,
        &query,
        &mxm_settings,
        &ResolvedSecrets::default(),
        &http,
        &mxm_cache,
        true,
    )
    .await;
    assert!(!explicit.ok);
    assert_eq!(explicit.error_code, Some(ProviderErrorCode::AuthRequired));
    assert!(explicit.skipped_reason.is_none());
    assert!(mxm_cache.get(&mxm_key).is_none(), "errors must never be cached");

    // 4. "<title> by <artist>" normalization never splits titles that merely contain " by ".
    let mut by_query = offline_query("Stand by Me", "Ben E. King", Some(180.0));
    assert!(strip_known_artist_suffix(&by_query).is_none());
    by_query.query_text = Some("Stand by Me by Ben E. King".to_string());
    let stripped = strip_known_artist_suffix(&by_query).expect("known artist suffix must split");
    assert_eq!(stripped.query_text.as_deref(), Some("Stand by Me"));

    by_query.query_text = Some("Side by Side".to_string());
    assert!(strip_known_artist_suffix(&by_query).is_none());
    by_query.query_text = Some("Piece by Piece".to_string());
    assert!(strip_known_artist_suffix(&by_query).is_none());

    let (split_title, split_artist) =
        split_trailing_by_artist("Stand by Me by Ben E. King").expect("right split");
    assert_eq!(split_title, "Stand by Me");
    assert_eq!(split_artist, "Ben E. King");

    // 5. Cache keys carry the v4 token so stale 0-candidate entries cannot be reused.
    let key = build_search_cache_key(ProviderId::Kugou, &query, tolerance, false);
    assert!(key.starts_with("[\"v4\","), "cache key must start with v4: {key}");
}

// ---------------------------------------------------------------------------
// Ranking, query variants, retry merge, batch cancel and error propagation
// ---------------------------------------------------------------------------

fn evaluated(
    id: &str,
    provider: ProviderId,
    title: &str,
    duration_sec: Option<f64>,
    raw_lyrics: &str,
    query: &ProviderSearchQuery,
) -> ProviderSearchCandidate {
    build_evaluated_candidate(
        EvaluatedCandidateDraft {
            id: id.to_string(),
            provider,
            title: title.to_string(),
            artist: query.artist.clone(),
            album: String::new(),
            duration_sec,
            raw_lyrics: raw_lyrics.to_string(),
            layers: None,
            attribution: None,
            source_url: None,
            video_id: None,
            credit_notes: None,
            explicit_lyric_type: None,
            override_check_reasons: Vec::new(),
            force_likely_match: None,
        },
        query,
        5.0,
    )
}

fn single_provider_settings(ids: &[ProviderId]) -> AppSettings {
    let mut settings = create_default_settings();
    settings.providers = ids
        .iter()
        .enumerate()
        .map(|(i, id)| ProviderConfig {
            id: *id,
            enabled: true,
            priority: (i + 1) as u32,
        })
        .collect();
    settings
}

fn normal_run(query: ProviderSearchQuery, ids: &[ProviderId]) -> OrchestratorConfig {
    OrchestratorConfig {
        track_id: "track".to_string(),
        file_path: None,
        query,
        settings: single_provider_settings(ids),
        secrets: ResolvedSecrets::default(),
        bypass_cache: false,
        cancel_flag: Arc::new(AtomicBool::new(false)),
        hold_synced_for_word: false,
        blocked_fingerprints: HashSet::new(),
        only_providers: None,
    }
}

fn offline_http() -> ProviderHttpClient {
    ProviderHttpClient::new(Arc::new(NetworkBlockerService::from_env()))
}

fn set_kugou_env(env: &mut ProviderTestEnv, base: &str) {
    for (key, path) in [
        ("LRC_EMBEDDER_TEST_KUGOU_SEARCH_URL", "search"),
        ("LRC_EMBEDDER_TEST_KUGOU_DOWNLOAD_URL", "download"),
        ("LRC_EMBEDDER_TEST_KUGOU_COMPLEXSEARCH_URL", "complexsearch"),
        ("LRC_EMBEDDER_TEST_KUGOU_KRCS_URL", "krcs"),
    ] {
        env.set(key, &format!("{base}/{path}"));
    }
}

#[test]
fn test_matching_part_number_and_timestamp_sanity() {
    assert_eq!(extract_part_numbers("Song Pt. II, Vol.3 #4"), [2, 3, 4].into());
    assert!(extract_part_numbers("Partial Mix, the party").is_empty());
    assert!(detect_part_number_mismatch("Story Part 1", "Story Pt. I").is_none());
    assert!(detect_part_number_mismatch("Story Part 1", "Story").is_none());
    assert!(detect_part_number_mismatch("Story Part 1", "Story Part 2").is_some());

    let query = offline_query("Story Part 1", "Artist", Some(100.0));
    let wrong = evaluated(
        "a",
        ProviderId::Lrclib,
        "Story Part 2",
        Some(100.0),
        "[00:01.00]One\n[00:02.00]Two",
        &query,
    );
    assert!(wrong.part_number_mismatch.is_some());
    assert!(!wrong.likely_match);

    let late = evaluated(
        "b",
        ProviderId::Lrclib,
        "Story Part 1",
        Some(100.0),
        "[00:01.00]One\n[01:46.00]Past the end",
        &query,
    );
    assert!(late.timestamp_sanity_issues.is_some());
    assert!(!late.likely_match);

    let stuck = parse_lyrics("[00:05.00]One\n[00:05.00]Two\n[00:05.00]Three");
    let repeated = crate::types::LyricDocument {
        lines: vec![stuck.lines[0].clone(), stuck.lines[0].clone()],
        ..stuck
    };
    assert!(check_timestamp_sanity(&repeated, Some(100.0)).is_some());
    assert!(check_timestamp_sanity(&parse_lyrics("plain text"), Some(100.0)).is_none());
}

#[test]
fn test_dedup_sort_priority_rows_then_closer_duration() {
    let query = offline_query("Song", "Artist", Some(200.0));
    let make = |id: &str, provider, duration, line: &str| {
        evaluated(id, provider, "Song", duration, &format!("[00:01.00]{line}"), &query)
    };
    let priority = [
        ((ProviderId::Kugou, LyricType::Synced), 1),
        ((ProviderId::Lrclib, LyricType::Synced), 2),
    ]
    .into();
    let sorted = deduplicate_and_sort_candidates(
        vec![
            make("unknown", ProviderId::Kugou, None, "a"),
            make("far", ProviderId::Kugou, Some(204.0), "b"),
            make("near", ProviderId::Kugou, Some(202.0), "c"),
            make("exact", ProviderId::Lrclib, Some(200.5), "d"),
        ],
        &priority,
    );
    let ids: Vec<&str> = sorted.iter().map(|c| c.id.as_str()).collect();
    // The priority row decides first; duration orders candidates from the same row.
    assert_eq!(ids, ["near", "far", "unknown", "exact"]);
}

#[test]
fn test_query_variants_are_deduped_and_bounded() {
    let noisy = offline_query("Song (Remastered) feat. Guest", "First, Second", Some(200.0));
    let variants = query_variants(&noisy);
    assert!(!variants.is_empty() && variants.len() <= 4);
    let mut keywords: Vec<(Option<String>, Option<String>)> = variants
        .iter()
        .map(|v| (v.query_text.clone(), v.artist_text.clone()))
        .collect();
    let total = keywords.len();
    keywords.sort();
    keywords.dedup();
    assert_eq!(keywords.len(), total);
    assert!(variants
        .iter()
        .all(|v| v.title == noisy.title && v.artist == noisy.artist));

    let clean = query_variants(&offline_query("Song", "Artist", None));
    assert_eq!(clean.len(), 1);
    assert_eq!(clean[0].artist_text.as_deref(), Some(""));

    let mut by = offline_query("Stand by Me", "Ben E. King", None);
    by.query_text = Some("Stand by Me".to_string());
    assert!(query_variants(&by)
        .iter()
        .all(|v| v.query_text.as_deref() == Some("Stand by Me")));

    // `artist_text` is part of the v4 cache key, including the difference between unset and empty.
    let base = offline_query("Song", "Artist", None);
    let mut empty_artist = base.clone();
    empty_artist.artist_text = Some(String::new());
    let key = |q: &ProviderSearchQuery| build_search_cache_key(ProviderId::Kugou, q, 5.0, false);
    assert!(key(&base).starts_with("[\"v4\","));
    assert_ne!(key(&base), key(&empty_artist));
}

#[tokio::test]
async fn test_orchestrator_query_variants_only_after_ok_empty() {
    let mut env = ProviderTestEnv::new();
    let payload = build_krc1_payload("[1000,500]<0,200,0>Hi");
    let server = spawn_loopback(32, move |req| {
        let line = req.lines().next().unwrap_or("");
        if line.contains("/download") {
            (200, kugou_download_json(&payload, 1))
        } else if line.contains("/complexsearch") {
            (200, r#"{"data":{"lists":[]}}"#.to_string())
        } else if line.contains("Remastered") {
            (200, r#"{"candidates":[]}"#.to_string())
        } else {
            (
                200,
                r#"{"candidates":[{"id":"1","accesskey":"k","song":"Song","singer":"Artist","duration":200000}]}"#
                    .to_string(),
            )
        }
    });
    set_kugou_env(&mut env, &server.base_url);
    let cache = LyricsSearchCache::new(&make_temp_dir("variants"));

    let response = search_track_with_priority(
        normal_run(
            offline_query("Song (Remastered)", "Artist", Some(200.0)),
            &[ProviderId::Kugou],
        ),
        &cache,
        &offline_http(),
        |_| {},
    )
    .await;

    assert_eq!(response.results.len(), 1);
    assert_eq!(response.results[0].candidates.len(), 1);
    assert_eq!(response.merged_candidates.len(), 1);
    // The first looser variant succeeded, so no further variant was sent.
    assert_eq!(server.request_lines("/download").len(), 1);
    assert_eq!(server.request_lines("/search?").len(), 3);
}

#[tokio::test]
async fn test_orchestrator_no_variant_after_transport_failure() {
    let mut env = ProviderTestEnv::new();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let attempts = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counter = attempts.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut socket) = stream else { continue };
            counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let _ = read_http_request(&mut socket);
        }
    });
    set_kugou_env(&mut env, &base);
    let cache = LyricsSearchCache::new(&make_temp_dir("no-variant"));
    let query = offline_query("Song (Remastered)", "Artist", Some(200.0));
    let key = build_search_cache_key(ProviderId::Kugou, &query, 5.0, false);

    let response = search_track_with_priority(
        normal_run(query, &[ProviderId::Kugou]),
        &cache,
        &offline_http(),
        |_| {},
    )
    .await;

    assert!(!response.results[0].ok);
    assert_eq!(attempts.load(std::sync::atomic::Ordering::SeqCst), 1);
    assert!(cache.get(&key).is_none());
}

#[tokio::test]
async fn test_orchestrator_no_variant_after_neutral_skip() {
    let mut env = ProviderTestEnv::new();
    let limusic_server = spawn_loopback(8, |_req| (200, "{}".to_string()));
    env.set("LRC_EMBEDDER_TEST_LIMUSIC_URL", &limusic_server.base_url);
    let cache = LyricsSearchCache::new(&make_temp_dir("neutral"));
    let calls = std::sync::atomic::AtomicUsize::new(0);

    let response = search_track_with_priority(
        normal_run(
            offline_query("Song (Remastered)", "Artist", Some(200.0)),
            &[ProviderId::Limusic, ProviderId::Musixmatch],
        ),
        &cache,
        &offline_http(),
        |_| {
            calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        },
    )
    .await;

    assert!(response.results.iter().all(|r| r.skipped_reason.is_some()));
    assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 2);
    assert_eq!(limusic_server.hits(), 0);
}

#[tokio::test]
async fn test_transport_and_http_failures_are_errors_and_never_cached() {
    let mut env = ProviderTestEnv::new();
    let http = offline_http();
    let cache = LyricsSearchCache::new(&make_temp_dir("errors"));
    let query = offline_query("Song", "Artist", Some(200.0));
    let dead = format!("http://127.0.0.1:{}", reserve_closed_port());

    for key in [
        "LRC_EMBEDDER_TEST_QQMUSIC_URL",
        "LRC_EMBEDDER_TEST_NETEASE_SEARCH_URL",
    ] {
        env.set(key, &dead);
    }
    for id in [ProviderId::Qqmusic, ProviderId::Netease] {
        let result = run_single_provider(
            id,
            &query,
            &single_provider_settings(&[id]),
            &ResolvedSecrets::default(),
            &http,
            &cache,
            false,
        )
        .await;
        assert!(!result.ok);
        let key = build_search_cache_key(id, &query, 5.0, false);
        assert!(cache.get(&key).is_none(), "{} cached a failure", id.as_str());
    }

    // QQ: a rejecting primary followed by empty fallbacks is an error, not "no results".
    let qq = spawn_loopback(16, |req| {
        let line = req.lines().next().unwrap_or("");
        if req.contains("DoSearchForQQMusicDesktop") {
            (500, "{}".to_string())
        } else if line.contains("smartbox") {
            (200, r#"{"data":{"song":{"itemlist":[]}}}"#.to_string())
        } else {
            (200, "{}".to_string())
        }
    });
    env.set("LRC_EMBEDDER_TEST_QQMUSIC_URL", &qq.base_url);
    env.set("LRC_EMBEDDER_TEST_QQMUSIC_FALLBACK_URL", &qq.base_url);
    env.set(
        "LRC_EMBEDDER_TEST_QQMUSIC_SMARTBOX_URL",
        &format!("{}/smartbox", qq.base_url),
    );
    assert!(qqmusic::search(&query, 5.0, &http).await.is_err());

    // QQ: a lyric fetch that cannot connect is an error too.
    let qq_songs = spawn_loopback(16, |req| {
        if req.contains("DoSearchForQQMusicDesktop") {
            (
                200,
                r#"{"code":0,"req_0":{"code":0,"data":{"body":{"song":{"list":[{"id":1,"mid":"m","name":"Song","interval":200}]}}}}}"#
                    .to_string(),
            )
        } else {
            (500, "{}".to_string())
        }
    });
    env.set("LRC_EMBEDDER_TEST_QQMUSIC_URL", &qq_songs.base_url);
    env.set("LRC_EMBEDDER_TEST_QQMUSIC_LYRIC_URL", &dead);
    assert!(qqmusic::search(&query, 5.0, &http).await.is_err());

    // NetEase: an HTML error page is neither "no results" nor a reason to chain to the fallback.
    let fallback = spawn_loopback(8, |_req| {
        (200, r#"{"code":200,"result":{"songs":[]}}"#.to_string())
    });
    env.set("LRC_EMBEDDER_TEST_NETEASE_FALLBACK_SEARCH_URL", &fallback.base_url);
    env.set("LRC_EMBEDDER_TEST_NETEASE_FALLBACK_LYRIC_URL", &fallback.base_url);
    let html = spawn_loopback(4, |_req| (503, "<html>blocked</html>".to_string()));
    env.set("LRC_EMBEDDER_TEST_NETEASE_SEARCH_URL", &html.base_url);
    let secrets = ResolvedSecrets::default();
    assert!(netease::search(&query, 5.0, &secrets, &http).await.is_err());
    assert_eq!(fallback.hits(), 0);

    // A 200 reply with no lyric text stays on the primary endpoint.
    let quiet = spawn_loopback(8, |req| {
        if req.lines().next().unwrap_or("").contains("lyric") {
            (200, r#"{"code":200}"#.to_string())
        } else {
            (
                200,
                r#"{"code":200,"result":{"songs":[{"id":7,"name":"Song","dt":200000}]}}"#.to_string(),
            )
        }
    });
    env.set("LRC_EMBEDDER_TEST_NETEASE_SEARCH_URL", &quiet.base_url);
    env.set(
        "LRC_EMBEDDER_TEST_NETEASE_LYRIC_URL",
        &format!("{}/lyric", quiet.base_url),
    );
    let (found, _) = netease::search(&query, 5.0, &secrets, &http).await.unwrap();
    assert!(found.is_empty());
    assert_eq!(fallback.hits(), 0);

    // An API rejection code does use the fallback.
    let rejected = spawn_loopback(4, |_req| (200, r#"{"code":-460}"#.to_string()));
    env.set("LRC_EMBEDDER_TEST_NETEASE_SEARCH_URL", &rejected.base_url);
    assert!(netease::search(&query, 5.0, &secrets, &http).await.is_ok());
    assert_eq!(fallback.hits(), 1);

    // LyricsPlus: HTML 404 pages from every mirror are a proxy failure.
    let parked = spawn_loopback(4, |_req| (404, "<html></html>".to_string()));
    env.set("LRC_EMBEDDER_TEST_LYRICSPLUS_URL", &parked.base_url);
    assert!(lyricsplus::search(&query, 5.0, &http).await.is_err());

    // LyricsPlus: a word-timed echo of the original line is still an echo.
    let echo = spawn_loopback(4, |_req| {
        (
            200,
            r#"{"lyrics":[{"time":1000,"text":"Hello","transliteration":{"syllabus":[{"text":"Hel","time":1000},{"text":"lo","time":1200}]}}]}"#
                .to_string(),
        )
    });
    env.set("LRC_EMBEDDER_TEST_LYRICSPLUS_URL", &echo.base_url);
    let (echoed, _) = lyricsplus::search(&query, 5.0, &http).await.unwrap();
    assert!(layer_raw_lyrics(&echoed[0], "romanization").is_none());

    // Kugou: an unreachable download host is an error.
    let search = spawn_loopback(8, |_req| {
        (
            200,
            r#"{"candidates":[{"id":"1","accesskey":"k","duration":200000}]}"#.to_string(),
        )
    });
    set_kugou_env(&mut env, &search.base_url);
    env.set("LRC_EMBEDDER_TEST_KUGOU_DOWNLOAD_URL", &dead);
    assert!(kugou::search(&query, 5.0, &http).await.is_err());
}

#[test]
fn test_retry_merge_reranks_and_applies_blacklist() {
    let query = offline_query("Song", "Artist", Some(200.0));
    let make = |id: &str, provider, duration, line: &str| {
        evaluated(id, provider, "Song", Some(duration), &format!("[00:01.00]{line}"), &query)
    };
    let mut kept = make("kept", ProviderId::Lrclib, 203.0, "kept");
    kept.sources = vec![ProviderId::Lrclib, ProviderId::Unison];
    let blocked_old = make("blocked-old", ProviderId::Lrclib, 200.0, "bad old");
    let blocked_new = make("blocked-new", ProviderId::Kugou, 200.0, "bad new");
    let blocked: HashSet<String> = [&blocked_old, &blocked_new]
        .iter()
        .map(|c| compute_lyric_fingerprint(&c.raw_lyrics))
        .collect();
    let retried = ProviderSearchResult {
        provider: ProviderId::Kugou,
        ok: true,
        candidates: vec![
            blocked_new,
            make("better", ProviderId::Kugou, 200.0, "better"),
            make("dupe", ProviderId::Kugou, 203.0, "kept"),
        ],
        elapsed_ms: 1,
        error_message: None,
        error_code: None,
        instrumental_detected: None,
        skipped_reason: None,
    };

    let merged = merge_retry_result(
        retried,
        vec![kept, blocked_old],
        &single_provider_settings(&[ProviderId::Kugou, ProviderId::Lrclib]),
        &blocked,
    );

    let ids: Vec<&str> = merged.merged_candidates.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(ids, ["better", "dupe"]);
    assert_eq!(merged.result.candidates.len(), 2);
    let sources = &merged.merged_candidates[1].sources;
    for id in [ProviderId::Lrclib, ProviderId::Unison, ProviderId::Kugou] {
        assert!(sources.contains(&id));
    }
}

#[tokio::test]
async fn test_batch_save_honors_cancel_and_releases_lock() {
    let dir = make_temp_dir("batch-save");
    let music = dir.join("lib");
    fs::create_dir_all(&music).unwrap();
    let items: Vec<BatchSaveTrackInput> = ["a", "b", "c"]
        .iter()
        .map(|name| {
            let path = music.join(format!("{name}.wav"));
            fs::write(&path, create_wav_bytes(100)).unwrap();
            BatchSaveTrackInput {
                track_id: (*name).to_string(),
                file_path: path.to_string_lossy().to_string(),
                raw_lyrics: "[00:01.00]Line".to_string(),
                mode: Some(SaveMode::Sidecar),
                line_roles: None,
            }
        })
        .collect();

    let drafts = DraftsStore::new(&dir);
    let layers = LayerRecordStore::new(&dir, Arc::new(SystemDpapiAdapter));
    let settings = SettingsStore::new(&dir).load();
    let allowed = vec![music.to_string_lossy().to_string()];
    let service = Arc::new(BatchService::new());
    let canceller = service.clone();
    let cancel_on_write: UnloadForSaveFn = Arc::new(move |_| {
        canceller.cancel();
        Box::pin(async {})
    });

    let results = service
        .save_batch(items.clone(), &[], &allowed, &settings, &drafts, &layers, &cancel_on_write, |_| {})
        .await
        .unwrap();

    assert_eq!(results.len(), 3);
    assert!(results[0].result.ok);
    for skipped in &results[1..] {
        assert!(!skipped.result.ok);
        assert_eq!(skipped.result.error_message.as_deref(), Some("Canceled by user."));
        assert!(skipped.updated_track.is_none());
    }
    assert!(!music.join("b.lrc").exists());

    // The lock was released and the flag is reset for the next run.
    let noop: UnloadForSaveFn = Arc::new(|_| Box::pin(async {}));
    let again = service
        .save_batch(items, &[], &allowed, &settings, &drafts, &layers, &noop, |_| {})
        .await
        .unwrap();
    assert!(again.iter().all(|r| r.result.ok));
}

fn batch_track(dir: &Path, id: &str, title: &str) -> TrackInfo {
    let path = dir.join(format!("{id}.wav"));
    fs::write(&path, create_wav_bytes(100)).unwrap();
    TrackInfo {
        id: id.to_string(),
        file_path: path.to_string_lossy().to_string(),
        file_name: format!("{id}.wav"),
        folder_path: dir.to_string_lossy().to_string(),
        format: AudioFormat::Wav,
        file_size_bytes: 244,
        modified_at_ms: 0,
        sidecar_modified_at_ms: None,
        metadata: TrackMetadata {
            title: title.to_string(),
            artist: "Batch Artist".to_string(),
            album: String::new(),
            album_artist: String::new(),
            duration_sec: 180.0,
            track_number: None,
            year: None,
        },
        embedded_lyrics_raw: None,
        extra_lyric_tags: Vec::new(),
        sidecar_lrc_path: None,
        sidecar_lyrics_raw: None,
        active_lyrics: parse_lyrics(""),
        status: LyricStatusBadge {
            lyric_type: LyricType::Empty,
            source: LyricSourceKind::None,
            has_embedded: false,
            has_sidecar: false,
            extra_tag_count: 0,
        },
        is_read_only: None,
        saved_line_roles: None,
        layer_role_status: None,
        ambiguous_role_options: None,
        youtube_video_id: None,
        youtube_match_confidence: None,
        youtube_match_confirmed: None,
    }
}

/// Answers like LRCLIB: timed lyrics for "Song n", untimed for "Plain", nothing otherwise.
fn batch_lrclib_reply(request: &str) -> (u16, String) {
    let line = request.lines().next().unwrap_or("");
    let title = ["Song%201", "Song%202", "Song%203", "Song%204", "Song%205", "Plain"]
        .into_iter()
        .find(|t| line.contains(t));
    // A real answer takes a moment; an instant one is read as coming from the cache.
    std::thread::sleep(std::time::Duration::from_millis(15));
    let Some(title) = title else {
        return if line.contains("/get?") {
            (404, "{}".to_string())
        } else {
            (200, "[]".to_string())
        };
    };
    let name = title.replace("%20", " ");
    let synced = if name == "Plain" {
        "null".to_string()
    } else {
        format!(r#""[00:01.00]{name} line""#)
    };
    let record = format!(
        r#"{{"id":1,"trackName":"{name}","artistName":"Batch Artist","albumName":"","duration":180,"instrumental":false,"plainLyrics":"{name} line","syncedLyrics":{synced}}}"#
    );
    if line.contains("/get?") {
        (200, record)
    } else {
        (200, format!("[{record}]"))
    }
}

struct BatchRun {
    dir: PathBuf,
    settings: AppSettings,
    http: ProviderHttpClient,
}

impl BatchRun {
    fn new(tag: &str) -> Self {
        let dir = make_temp_dir(tag);
        let mut settings = SettingsStore::new(&dir).load();
        settings
            .providers
            .retain(|p| matches!(p.id, ProviderId::Netease | ProviderId::Lrclib));
        for p in &mut settings.providers {
            p.enabled = true;
        }
        Self {
            dir,
            settings,
            http: ProviderHttpClient::new(Arc::new(NetworkBlockerService::from_env())),
        }
    }

    async fn fetch(
        &self,
        service: &BatchService,
        tracks: &[TrackInfo],
        on_progress: impl Fn(BatchProgressUpdate) + Send + Sync,
    ) -> Vec<BatchFetchItemResult> {
        self.fetch_with(service, tracks, 4, on_progress, |_| {}).await
    }

    async fn fetch_with(
        &self,
        service: &BatchService,
        tracks: &[TrackInfo],
        parallel: usize,
        on_progress: impl Fn(BatchProgressUpdate) + Send + Sync,
        on_track: impl Fn(BatchTrackUpdate) + Send + Sync,
    ) -> Vec<BatchFetchItemResult> {
        let ids: Vec<String> = tracks.iter().map(|t| t.id.clone()).collect();
        // A new cache each time, so an earlier run cannot answer for this one.
        let cache = LyricsSearchCache::new(&make_temp_dir("batch-cache"));
        service
            .fetch_batch(
                &ids,
                tracks,
                &self.settings,
                &ResolvedSecrets::default(),
                &cache,
                &RemovedLyricsStore::new(&self.dir),
                &self.http,
                parallel,
                on_progress,
                on_track,
            )
            .await
            .unwrap()
    }
}

fn set_batch_netease(env: &mut ProviderTestEnv, base: &str) {
    for key in [
        "LRC_EMBEDDER_TEST_NETEASE_SEARCH_URL",
        "LRC_EMBEDDER_TEST_NETEASE_LYRIC_URL",
        "LRC_EMBEDDER_TEST_NETEASE_FALLBACK_SEARCH_URL",
        "LRC_EMBEDDER_TEST_NETEASE_FALLBACK_LYRIC_URL",
    ] {
        env.set(key, base);
    }
}

#[tokio::test]
async fn test_batch_fetches_sorts_and_saves_a_queue_end_to_end() {
    let mut env = ProviderTestEnv::new();
    let lrclib = spawn_loopback(200, batch_lrclib_reply);
    env.set("LRC_EMBEDDER_TEST_LRCLIB_URL", &lrclib.base_url);
    let netease = spawn_loopback(200, |_| (403, "forbidden".to_string()));
    set_batch_netease(&mut env, &netease.base_url);

    let run = BatchRun::new("batch-run");
    let music = run.dir.join("lib");
    fs::create_dir_all(&music).unwrap();
    let tracks: Vec<TrackInfo> = [("t1", "Song 1"), ("t2", "Plain"), ("t3", "Unknown"), ("t4", "Song 2")]
        .iter()
        .map(|(id, title)| batch_track(&music, id, title))
        .collect();
    let service = BatchService::new();

    let results = run.fetch(&service, &tracks, |_| {}).await;
    let statuses: Vec<BatchFetchStatus> = results.iter().map(|r| r.status).collect();
    assert_eq!(
        statuses,
        [
            BatchFetchStatus::Matched,
            BatchFetchStatus::NeedsReview,
            BatchFetchStatus::NoMatch,
            BatchFetchStatus::Matched,
        ]
    );
    // Each track gets its own words.
    assert_eq!(results[0].raw_lyrics.as_deref(), Some("[00:01.00]Song 1 line"));
    assert_eq!(results[3].raw_lyrics.as_deref(), Some("[00:01.00]Song 2 line"));

    // A region block is reported once, and that source is not asked about later tracks.
    assert_eq!(results[0].region_blocked, Some(vec![ProviderId::Netease]));
    assert!(results[1..].iter().all(|r| r.region_blocked.is_none()));
    // NetEase encrypts what it sends, so count requests: only the first track reaches it.
    assert_eq!(netease.hits(), 1);

    // Saving the matches writes each file's sidecar and counts as it goes.
    let items: Vec<BatchSaveTrackInput> = results
        .iter()
        .filter(|r| r.status == BatchFetchStatus::Matched)
        .map(|r| BatchSaveTrackInput {
            track_id: r.track_id.clone(),
            file_path: tracks.iter().find(|t| t.id == r.track_id).unwrap().file_path.clone(),
            raw_lyrics: r.raw_lyrics.clone().unwrap(),
            mode: Some(SaveMode::Sidecar),
            line_roles: r.line_roles.clone(),
        })
        .collect();
    let steps = std::sync::Mutex::new(Vec::new());
    let noop: UnloadForSaveFn = Arc::new(|_| Box::pin(async {}));
    let saved = service
        .save_batch(
            items,
            &tracks,
            &[music.to_string_lossy().to_string()],
            &run.settings,
            &DraftsStore::new(&run.dir),
            &LayerRecordStore::new(&run.dir, Arc::new(SystemDpapiAdapter)),
            &noop,
            |p| steps.lock().unwrap().push((p.completed, p.succeeded, p.failed)),
        )
        .await
        .unwrap();
    assert!(saved.iter().all(|s| s.result.ok && s.updated_track.is_some()));
    assert_eq!(*steps.lock().unwrap(), [(0, 0, 0), (1, 1, 0), (2, 2, 0)]);
    assert_eq!(fs::read_to_string(music.join("t1.lrc")).unwrap(), "[00:01.00]Song 1 line");
    assert_eq!(fs::read_to_string(music.join("t4.lrc")).unwrap(), "[00:01.00]Song 2 line");
    assert!(!music.join("t2.lrc").exists());
}

#[tokio::test]
async fn test_batch_drops_a_source_that_keeps_failing() {
    let mut env = ProviderTestEnv::new();
    let lrclib = spawn_loopback(200, batch_lrclib_reply);
    env.set("LRC_EMBEDDER_TEST_LRCLIB_URL", &lrclib.base_url);
    let netease = spawn_loopback(200, |_| (500, "{}".to_string()));
    set_batch_netease(&mut env, &netease.base_url);

    let run = BatchRun::new("batch-failing");
    let tracks: Vec<TrackInfo> = (1..=5)
        .map(|n| batch_track(&run.dir, &format!("t{n}"), &format!("Song {n}")))
        .collect();

    let results = run.fetch(&BatchService::new(), &tracks, |_| {}).await;

    assert!(results.iter().all(|r| r.status == BatchFetchStatus::Matched));
    assert!(results.iter().all(|r| r.region_blocked.is_none()));
    // NetEase encrypts what it sends, so count requests: one each for the first three tracks.
    assert_eq!(netease.hits(), 3);
}

fn video_hit(id: &str, title: &str, artist: &str, album: &str, length: f64) -> VideoHit {
    VideoHit {
        video_id: id.to_string(),
        title: title.to_string(),
        artist: artist.to_string(),
        album: album.to_string(),
        duration_sec: Some(length),
    }
}

fn pick_for(title: &str, artist: &str, length: f64, hits: &[VideoHit]) -> Option<(String, bool)> {
    let target = VideoTarget {
        title,
        artist,
        album: "",
        duration_sec: Some(length),
    };
    pick_video(target, hits, 5.0).map(|p| (p.hit.video_id, p.sure))
}

#[test]
fn test_video_match_takes_the_same_recording() {
    let hits = [
        video_hit("live", "Skyline (Live)", "The Owls", "", 200.0),
        video_hit("remix", "Skyline (Night Remix)", "The Owls", "", 200.0),
        video_hit("cover", "Skyline", "Some Tribute Band", "", 200.0),
        video_hit("long", "Skyline", "The Owls", "", 260.0),
        video_hit("near", "Skyline", "The Owls", "", 202.0),
        video_hit("same", "Skyline", "The Owls", "", 200.0),
    ];
    // The closest length wins, even from lower down the list.
    assert_eq!(pick_for("Skyline", "Owls", 200.0, &hits), Some(("same".into(), true)));
    // Asking for the live take gets the live take.
    assert_eq!(
        pick_for("Skyline - Live at the Hall", "The Owls", 200.0, &hits),
        Some(("live".into(), true))
    );
    // Nothing but other recordings means no link at all.
    assert_eq!(pick_for("Skyline", "The Owls", 200.0, &hits[..4]), None);
    assert_eq!(pick_for("Harbour", "The Owls", 200.0, &hits), None);
}

#[test]
fn test_video_match_reads_past_release_wording_and_credits() {
    let one = |title: &str, artist: &str| [video_hit("v", title, artist, "", 200.0)];
    let sure = Some(("v".to_string(), true));
    assert_eq!(
        pick_for("Kesariya (From \"Brahmastra\")", "Arijit Singh", 200.0, &one("Kesariya", "Arijit Singh")),
        sure
    );
    assert_eq!(
        pick_for("Skyline - Remastered 2011", "Owls", 200.0, &one("Skyline", "Owls")),
        sure
    );
    assert_eq!(
        pick_for("Skyline (feat. Ada)", "Owls; Ada", 200.0, &one("Skyline", "Owls & Ada")),
        sure
    );
    assert_eq!(pick_for("Don't Stop", "Owls", 200.0, &one("Dont Stop", "Owls")), sure);
}

#[test]
fn test_video_match_holds_back_when_unsure_or_different() {
    let one = |title: &str, length: f64| [video_hit("v", title, "Owls", "", length)];
    let unsure = Some(("v".to_string(), false));
    // Within the allowed difference, but too far to trust unasked.
    assert_eq!(pick_for("Skyline", "Owls", 200.0, &one("Skyline", 204.0)), unsure);
    // Nobody is named on the file.
    assert_eq!(pick_for("Skyline", "", 200.0, &one("Skyline", 200.0)), unsure);
    // The album shows a live recording the title does not mention.
    let target = VideoTarget {
        title: "Skyline",
        artist: "Owls",
        album: "Nights",
        duration_sec: Some(200.0),
    };
    let live = [video_hit("v", "Skyline", "Owls", "Live in Pune", 200.0)];
    assert!(pick_video(target, &live, 5.0).is_some_and(|p| !p.sure));

    for (wanted, found) in [
        ("Skyline", "Skyline (Female Version)"),
        ("Skyline Part 1", "Skyline Part 2"),
        ("Interlude", "Interlude 2"),
        // Vowel signs tell these two Hindi words apart.
        ("दिल", "दल"),
    ] {
        assert_eq!(pick_for(wanted, "Owls", 200.0, &one(found, 200.0)), None, "{wanted} / {found}");
    }
}

fn ytm_song_row(id: &str, title: &str, length: &str) -> serde_json::Value {
    let text = |runs: serde_json::Value| {
        serde_json::json!({ "musicResponsiveListItemFlexColumnRenderer": { "text": { "runs": runs } } })
    };
    serde_json::json!({ "musicResponsiveListItemRenderer": {
        "playlistItemData": { "videoId": id },
        "flexColumns": [
            text(serde_json::json!([{ "text": title }])),
            text(serde_json::json!([
                { "text": "Batch Artist" }, { "text": " • " },
                { "text": "Batch Album" }, { "text": " • " }, { "text": length }
            ])),
        ],
    }})
}

/// Answers a song search by the title asked for.
fn batch_ytm_reply(request: &str) -> (u16, String) {
    let rows = if request.contains("Exact") {
        vec![
            ytm_song_row("exactLive01", "Exact (Live)", "3:00"),
            ytm_song_row("exactSong01", "Exact", "3:00"),
        ]
    } else if request.contains("Doubt") {
        vec![ytm_song_row("doubtSong01", "Doubt", "3:04")]
    } else if request.contains("Retry") && !request.contains("From") {
        vec![ytm_song_row("retrySong01", "Retry", "3:01")]
    } else {
        Vec::new()
    };
    (200, serde_json::json!({ "contents": rows }).to_string())
}

fn batch_limusic_reply(_: &str) -> (u16, String) {
    let lines = r#"{"lines":[{"time_ms":1000,"text":"From Limusic"}]}"#;
    (200, lines.to_string())
}

fn use_limusic_and_lrclib(run: &mut BatchRun) {
    run.settings = SettingsStore::new(&run.dir).load();
    run.settings
        .providers
        .retain(|p| matches!(p.id, ProviderId::Limusic | ProviderId::Lrclib));
    for p in &mut run.settings.providers {
        p.enabled = true;
    }
}

#[tokio::test]
async fn test_batch_finds_video_ids_so_limusic_can_answer() {
    let mut env = ProviderTestEnv::new();
    let lrclib = spawn_loopback(200, batch_lrclib_reply);
    env.set("LRC_EMBEDDER_TEST_LRCLIB_URL", &lrclib.base_url);
    let ytm = spawn_loopback(50, batch_ytm_reply);
    env.set("LRC_EMBEDDER_TEST_YTMUSIC_URL", &ytm.base_url);
    let limusic_server = spawn_loopback(50, batch_limusic_reply);
    env.set("LRC_EMBEDDER_TEST_LIMUSIC_URL", &limusic_server.base_url);

    let mut run = BatchRun::new("batch-video");
    use_limusic_and_lrclib(&mut run);
    let mut tracks: Vec<TrackInfo> = [
        ("exact", "Exact"),
        ("doubt", "Doubt"),
        ("none", "Nothing"),
        ("retry", "Retry (From \"A Film\")"),
        ("linked", "Linked"),
    ]
    .iter()
    .map(|(id, title)| batch_track(&run.dir, id, title))
    .collect();
    tracks[4].youtube_video_id = Some("chosenByMe1".to_string());
    tracks[4].youtube_match_confidence = Some("sure".to_string());

    let results = run.fetch(&BatchService::new(), &tracks, |_| {}).await;

    let picks: Vec<Option<(&str, bool)>> = results
        .iter()
        .map(|r| r.youtube_match.as_ref().map(|m| (m.video_id.as_str(), m.sure)))
        .collect();
    assert_eq!(
        picks,
        [
            Some(("exactSong01", true)),
            Some(("doubtSong01", false)),
            None,
            Some(("retrySong01", true)),
            None,
        ]
    );
    let statuses: Vec<BatchFetchStatus> = results.iter().map(|r| r.status).collect();
    assert_eq!(
        statuses,
        [
            BatchFetchStatus::Matched,
            BatchFetchStatus::NeedsReview,
            BatchFetchStatus::NoMatch,
            BatchFetchStatus::Matched,
            BatchFetchStatus::Matched,
        ]
    );
    assert_eq!(results[0].provider, Some(ProviderId::Limusic));
    assert!(results[1]
        .review_reasons
        .as_ref()
        .is_some_and(|r| r.iter().any(|x| x.contains("Unsure YouTube Music video ID"))));
    // One search each, a second plainer one for the film song, none for the linked track.
    assert_eq!(ytm.hits(), 5);
    for id in ["exactSong01", "doubtSong01", "retrySong01", "chosenByMe1"] {
        assert_eq!(limusic_server.request_lines(id).len(), 1, "{id}");
    }

    // Only sure picks are written to tracks, and a link chosen meanwhile is kept.
    let mut library = tracks.clone();
    library[3].youtube_video_id = Some("pickedLater".to_string());
    assert!(link_sure_videos(&mut library, &results));
    let linked: Vec<Option<&str>> = library.iter().map(|t| t.youtube_video_id.as_deref()).collect();
    assert_eq!(
        linked,
        [Some("exactSong01"), None, None, Some("pickedLater"), Some("chosenByMe1")]
    );
    assert_eq!(library[0].youtube_match_confirmed.as_deref(), Some("auto"));
    assert!(!link_sure_videos(&mut library, &results));
}

#[tokio::test]
async fn test_batch_stops_searching_for_videos_when_search_keeps_failing() {
    let mut env = ProviderTestEnv::new();
    let lrclib = spawn_loopback(200, batch_lrclib_reply);
    env.set("LRC_EMBEDDER_TEST_LRCLIB_URL", &lrclib.base_url);
    let ytm = spawn_loopback(50, |_| (500, "{}".to_string()));
    env.set("LRC_EMBEDDER_TEST_YTMUSIC_URL", &ytm.base_url);

    let mut run = BatchRun::new("batch-video-down");
    use_limusic_and_lrclib(&mut run);
    let tracks: Vec<TrackInfo> = (1..=5)
        .map(|n| batch_track(&run.dir, &format!("t{n}"), &format!("Song {n}")))
        .collect();

    let results = run.fetch(&BatchService::new(), &tracks, |_| {}).await;

    assert!(results.iter().all(|r| r.status == BatchFetchStatus::Matched));
    assert!(results.iter().all(|r| r.youtube_match.is_none()));
    assert_eq!(ytm.hits(), 3);
}

#[tokio::test]
async fn test_unsure_video_id_is_not_used_by_youtube_lyrics() {
    let mut env = ProviderTestEnv::new();
    let ytm = spawn_loopback(10, |_| (200, r#"{"contents":[]}"#.to_string()));
    env.set("LRC_EMBEDDER_TEST_YTMUSIC_URL", &ytm.base_url);
    let mut query = offline_query("Skyline", "Owls", None);
    query.youtube_video_id = Some("guessedOne1".to_string());
    query.youtube_match_confidence = Some("unsure".to_string());
    let http = ProviderHttpClient::new(Arc::new(NetworkBlockerService::from_env()));

    ytmusic_innertube::search_lyrics(&query, 5.0, &ResolvedSecrets::default(), &http)
        .await
        .unwrap();

    // It searches by name, as it would for an unlinked track.
    assert!(!ytm.request_lines("/youtubei/v1/search").is_empty());
    assert!(ytm.requests().iter().all(|r| !r.contains("guessedOne1")));
}

/// A server that takes a while to answer each request and notes how many it held at once.
struct SlowServer {
    base_url: String,
    most_at_once: Arc<std::sync::atomic::AtomicUsize>,
}

fn spawn_slow_loopback(reply: fn(&str) -> (u16, String)) -> SlowServer {
    use std::sync::atomic::AtomicUsize;
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let most_at_once = Arc::new(AtomicUsize::new(0));
    let most = most_at_once.clone();
    let open = Arc::new(AtomicUsize::new(0));
    std::thread::spawn(move || {
        for mut socket in listener.incoming().flatten() {
            let (open, most) = (open.clone(), most.clone());
            std::thread::spawn(move || {
                let request = read_http_request(&mut socket);
                most.fetch_max(open.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
                std::thread::sleep(std::time::Duration::from_millis(150)); // server latency
                let (status, body) = reply(&request);
                open.fetch_sub(1, Ordering::SeqCst);
                let response = format!(
                    "HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = socket.write_all(response.as_bytes());
            });
        }
    });
    SlowServer {
        base_url: format!("http://127.0.0.1:{port}"),
        most_at_once,
    }
}

#[tokio::test]
async fn test_batch_works_on_several_tracks_at_once_and_keeps_their_order() {
    let mut env = ProviderTestEnv::new();
    let lrclib = spawn_slow_loopback(batch_lrclib_reply);
    env.set("LRC_EMBEDDER_TEST_LRCLIB_URL", &lrclib.base_url);

    let mut run = BatchRun::new("batch-parallel");
    run.settings.providers.retain(|p| p.id == ProviderId::Lrclib);
    let tracks: Vec<TrackInfo> = (0..10)
        .map(|n| batch_track(&run.dir, &format!("t{n}"), &format!("Song {}", n % 5 + 1)))
        .collect();
    let steps = std::sync::Mutex::new(Vec::new());

    let results = run
        .fetch(&BatchService::new(), &tracks, |p| {
            steps.lock().unwrap().push((p.completed, p.succeeded, p.failed));
        })
        .await;

    assert_eq!(lrclib.most_at_once.load(Ordering::SeqCst), 4);
    for (n, result) in results.iter().enumerate() {
        assert_eq!(result.track_id, format!("t{n}"));
        let line = format!("[00:01.00]Song {} line", n % 5 + 1);
        assert_eq!(result.raw_lyrics.as_deref(), Some(line.as_str()));
    }
    let steps = steps.into_inner().unwrap();
    assert!(steps.windows(2).all(|w| w[0].0 <= w[1].0), "{steps:?}");
    assert_eq!(steps.last(), Some(&(10, 10, 0)));
}

#[tokio::test]
async fn test_batch_follows_the_chosen_width_and_reports_each_track() {
    let mut env = ProviderTestEnv::new();
    let lrclib = spawn_slow_loopback(batch_lrclib_reply);
    env.set("LRC_EMBEDDER_TEST_LRCLIB_URL", &lrclib.base_url);

    let mut run = BatchRun::new("batch-width");
    run.settings.providers.retain(|p| p.id == ProviderId::Lrclib);
    let mut tracks: Vec<TrackInfo> = (0..6)
        .map(|n| batch_track(&run.dir, &format!("t{n}"), &format!("Song {}", n % 5 + 1)))
        .collect();
    tracks[5].metadata.title = "Unknown".to_string();
    let updates = std::sync::Mutex::new(Vec::new());

    let results = run
        .fetch_with(&BatchService::new(), &tracks, 2, |_| {}, |u| updates.lock().unwrap().push(u))
        .await;

    assert_eq!(lrclib.most_at_once.load(Ordering::SeqCst), 2);
    let updates = updates.into_inner().unwrap();
    assert_eq!(updates.len(), 12);
    for track in &tracks {
        let mine: Vec<&BatchTrackUpdate> =
            updates.iter().filter(|u| u.track_id == track.id).collect();
        // Each track is first reported as being searched, then as finished.
        assert_eq!(mine.len(), 2, "{}", track.id);
        assert_eq!(mine[0].status, None);
        assert!(mine[0].elapsed_ms.is_none());
        assert!(mine[1].status.is_some());
        assert!(mine[1].elapsed_ms.is_some_and(|ms| ms >= 100), "{:?}", mine[1]);
    }
    let last = updates.iter().find(|u| u.track_id == "t0" && u.status.is_some()).unwrap();
    assert_eq!(last.status, Some(BatchFetchStatus::Matched));
    assert_eq!(last.provider, Some(ProviderId::Lrclib));
    assert_eq!(results[5].status, BatchFetchStatus::NoMatch);

    // A width that makes no sense is brought into range.
    let one = std::sync::atomic::AtomicUsize::new(0);
    run.fetch_with(&BatchService::new(), &tracks[..2], 0, |_| {}, |u| {
        if u.status.is_none() {
            one.fetch_add(1, Ordering::SeqCst);
        }
    })
    .await;
    assert_eq!(one.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn test_canceled_batch_still_reports_the_tracks_it_skipped() {
    let mut env = ProviderTestEnv::new();
    let closed = format!("http://127.0.0.1:{}", reserve_closed_port());
    env.set("LRC_EMBEDDER_TEST_LRCLIB_URL", &closed);
    set_batch_netease(&mut env, &closed);

    let run = BatchRun::new("batch-canceled-updates");
    let tracks: Vec<TrackInfo> = (1..=4)
        .map(|n| batch_track(&run.dir, &format!("t{n}"), &format!("Song {n}")))
        .collect();
    let service = BatchService::new();
    let updates = std::sync::Mutex::new(Vec::new());

    run.fetch_with(&service, &tracks, 2, |_| service.cancel(), |u| updates.lock().unwrap().push(u))
        .await;

    let updates = updates.into_inner().unwrap();
    for track in &tracks {
        let last = updates.iter().rev().find(|u| u.track_id == track.id).unwrap();
        assert_eq!(last.status, Some(BatchFetchStatus::Canceled), "{}", track.id);
    }
}

#[tokio::test]
async fn test_search_on_screen_asks_every_source_at_once() {
    let mut env = ProviderTestEnv::new();
    let server = spawn_slow_loopback(|_| (404, "{}".to_string()));
    env.set("LRC_EMBEDDER_TEST_LRCLIB_URL", &server.base_url);
    env.set("LRC_EMBEDDER_TEST_LIMUSIC_URL", &server.base_url);
    set_batch_netease(&mut env, &server.base_url);

    let dir = make_temp_dir("search-parallel");
    let mut settings = SettingsStore::new(&dir).load();
    let wanted = [ProviderId::Lrclib, ProviderId::Limusic, ProviderId::Netease];
    settings.providers.retain(|p| wanted.contains(&p.id));
    for p in &mut settings.providers {
        p.enabled = true;
    }
    let order: Vec<ProviderId> = settings.providers.iter().map(|p| p.id).collect();
    let mut query = offline_query("Skyline", "Owls", Some(200.0));
    query.youtube_video_id = Some("videoId0001".to_string());

    let response = search_track_with_priority(
        OrchestratorConfig {
            track_id: "t".to_string(),
            file_path: None,
            query,
            settings,
            secrets: ResolvedSecrets::default(),
            bypass_cache: true,
            cancel_flag: Arc::new(AtomicBool::new(false)),
            hold_synced_for_word: false,
            blocked_fingerprints: HashSet::new(),
            only_providers: None,
        },
        &LyricsSearchCache::new(&dir),
        &ProviderHttpClient::new(Arc::new(NetworkBlockerService::from_env())),
        |_| {},
    )
    .await;

    assert_eq!(server.most_at_once.load(Ordering::SeqCst), 3);
    // Results still come back in the order the sources are set in.
    let answered: Vec<ProviderId> = response.results.iter().map(|r| r.provider).collect();
    assert_eq!(answered, order);
}

#[test]
fn test_search_cache_holds_writes_until_flushed() {
    let dir = make_temp_dir("cache-writes");
    let cache = LyricsSearchCache::new(&dir);
    let stored = |key: &str| LyricsSearchCache::new(&dir).get(key).is_some();

    cache.set("first".into(), ProviderId::Lrclib, Vec::new(), false);
    cache.set("second".into(), ProviderId::Lrclib, Vec::new(), false);
    assert!(cache.get("second").is_some());
    assert!(stored("first") && !stored("second"));

    cache.flush();
    assert!(stored("second"));
}

#[tokio::test]
async fn test_batch_offline_and_cancel_are_reported_honestly() {
    let mut env = ProviderTestEnv::new();
    let closed = format!("http://127.0.0.1:{}", reserve_closed_port());
    env.set("LRC_EMBEDDER_TEST_LRCLIB_URL", &closed);
    set_batch_netease(&mut env, &closed);

    let run = BatchRun::new("batch-offline");
    let tracks: Vec<TrackInfo> = (1..=3)
        .map(|n| batch_track(&run.dir, &format!("t{n}"), &format!("Song {n}")))
        .collect();
    let service = BatchService::new();

    // Offline is an error, not "no lyrics", and no source is called region blocked.
    let offline = run.fetch(&service, &tracks, |_| {}).await;
    for r in &offline {
        assert_eq!(r.status, BatchFetchStatus::Error, "{:?}", r.error_message);
        assert_eq!(r.error_message.as_deref(), Some("No lyric source could be reached."));
        assert!(r.region_blocked.is_none());
    }

    let canceled = run.fetch(&service, &tracks, |_| service.cancel()).await;
    assert!(canceled.iter().all(|r| r.status == BatchFetchStatus::Canceled));
    assert_eq!(canceled.len(), 3);

    // The lock was released, so the next run is accepted.
    assert_eq!(run.fetch(&service, &tracks, |_| {}).await.len(), 3);
}

#[tokio::test]
async fn test_musixmatch_refusal_reports_server_reason_without_token() {
    let token = "offline-refusal-token-123456";
    let server = spawn_loopback(16, move |request| {
        let line = request.lines().next().unwrap_or("");
        if line.starts_with("GET / ") {
            (200, r#"<script src="/_next/static/chunks/app-cfg.js"></script>"#.to_string())
        } else if line.contains("app-cfg.js") {
            (200, r#"var c={CLIENT_KEY:"offline-signing-key-0123456789"};"#.to_string())
        } else if line.contains("Echoed") {
            (403, format!("<html>\n  blocked request for {token} </html>"))
        } else {
            (401, r#"{"message":{"header":{"status_code":401,"hint":"captcha"}}}"#.to_string())
        }
    });
    let secrets = ResolvedSecrets {
        musixmatch_token: Some(token.to_string()),
        ..Default::default()
    };
    let http = ProviderHttpClient::new(Arc::new(NetworkBlockerService::from_env()));
    let ws_base = format!("{}/ws/1.1", server.base_url);

    for (title, expected_code, expected) in [
        (
            "Hinted",
            ProviderErrorCode::AuthRequired,
            "rejected usertoken or signature (HTTP 401, hint: captcha)",
        ),
        (
            "Echoed",
            ProviderErrorCode::Network,
            "blocked the request (HTTP 403, reply: <html> blocked request for [REDACTED] </html>)",
        ),
    ] {
        let query = ProviderSearchQuery {
            title: title.to_string(),
            artist: "Artist".to_string(),
            album: None,
            duration_sec: None,
            query_text: None,
            artist_text: None,
            youtube_video_id: None,
            youtube_match_confidence: None,
        };
        let (code, message) = musixmatch::search_with_urls(
            &query,
            5.0,
            &secrets,
            &http,
            &server.base_url,
            &ws_base,
            Some("20261213"),
        )
        .await
        .unwrap_err();
        assert_eq!(code, expected_code, "{message}");
        assert!(message.contains(expected), "{message}");
        assert!(!message.contains(token), "{message}");
    }
}

#[test]
fn test_old_settings_get_new_priority_list_once() {
    let dir = make_temp_dir("le4-priority");
    let mut old = serde_json::to_value(create_default_settings()).unwrap();
    old.as_object_mut().unwrap().remove("priorityOrder");
    old.as_object_mut().unwrap().remove("settingsVersion");
    old["providers"] = serde_json::json!([
        {"id": "musixmatch", "enabled": true, "priority": 1},
        {"id": "netease", "enabled": false, "priority": 2},
        {"id": "qqmusic", "enabled": false, "priority": 3},
        {"id": "limusic", "enabled": false, "priority": 4},
        {"id": "kugou", "enabled": false, "priority": 5}
    ]);
    fs::write(dir.join("settings.json"), old.to_string()).unwrap();

    let store = SettingsStore::new(&dir);
    let mut loaded = store.load();
    let enabled = |s: &AppSettings, id| s.providers.iter().find(|p| p.id == id).unwrap().enabled;
    assert!(enabled(&loaded, ProviderId::Limusic));
    assert!(enabled(&loaded, ProviderId::Netease));
    assert!(enabled(&loaded, ProviderId::Qqmusic));
    assert!(!enabled(&loaded, ProviderId::Musixmatch));
    assert!(!enabled(&loaded, ProviderId::Kugou), "other switches are kept");
    assert_eq!(loaded.priority_order, default_priority_order());
    assert_eq!(loaded.providers[0].id, ProviderId::Limusic);

    // A source switched off later stays off, Limusic included; only Musixmatch is fixed.
    for p in &mut loaded.providers {
        p.enabled = matches!(p.id, ProviderId::Musixmatch);
    }
    store.save(loaded).unwrap();
    let again = store.load();
    assert!(!enabled(&again, ProviderId::Netease));
    assert!(!enabled(&again, ProviderId::Limusic));
    assert!(!enabled(&again, ProviderId::Musixmatch));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_priority_rows_mix_formats_and_keep_the_saved_order() {
    let row = |provider, format| PriorityEntry { provider, format };
    let mut settings = create_default_settings();
    settings.priority_order = vec![
        row(ProviderId::Lrclib, LyricType::Synced),
        row(ProviderId::Kugou, LyricType::Word),
        row(ProviderId::Limusic, LyricType::Synced),
        row(ProviderId::Lrclib, LyricType::Word),
        row(ProviderId::Kugou, LyricType::Word),
    ];
    let order = sanitize_settings(settings).priority_order;
    assert_eq!(order.len(), default_priority_order().len());
    assert_eq!(
        order[..4],
        [
            row(ProviderId::Lrclib, LyricType::Synced),
            row(ProviderId::Kugou, LyricType::Word),
            row(ProviderId::Limusic, LyricType::Synced),
            row(ProviderId::Limusic, LyricType::Word),
        ],
        "Limusic is not pinned; unsupported and repeated rows are dropped, missing ones appended"
    );
    assert_eq!(default_priority_order()[0], row(ProviderId::Limusic, LyricType::Word));

    let query = offline_query("Song", "Artist", Some(200.0));
    let synced = evaluated("s", ProviderId::Lrclib, "Song", Some(200.0), "[00:01.00]a", &query);
    let word = evaluated(
        "w",
        ProviderId::Kugou,
        "Song",
        Some(200.0),
        "[00:01.00]<00:01.00>b <00:01.50>c",
        &query,
    );
    assert_eq!(word.lyric_type, LyricType::Word);
    let ranks = [
        ((ProviderId::Lrclib, LyricType::Synced), 1),
        ((ProviderId::Kugou, LyricType::Word), 2),
    ]
    .into();
    let sorted = deduplicate_and_sort_candidates(vec![word, synced], &ranks);
    assert_eq!(sorted[0].id, "s", "a synced row may outrank a word-by-word row");
}

#[test]
fn test_only_identical_results_are_folded_together() {
    let query = offline_query("Song", "Artist", Some(200.0));
    let make = |id: &str, provider, raw: &str| {
        evaluated(id, provider, "Song", Some(200.0), raw, &query)
    };
    let base = "[00:01.00]Hello\n[00:05.00]World";
    let sorted = deduplicate_and_sort_candidates(
        vec![
            make("first", ProviderId::Kugou, base),
            make("copy", ProviderId::Kugou, base),
            make("elsewhere", ProviderId::Lrclib, base),
            make("retimed", ProviderId::Kugou, "[00:02.00]Hello\n[00:05.00]World"),
            make("translated", ProviderId::Kugou, "[00:01.00]Hello\n[00:01.00]Bonjour\n[00:05.00]World"),
        ],
        &Default::default(),
    );

    assert_eq!(sorted.len(), 3, "a different time or an added line is not a duplicate");
    let folded = sorted.iter().find(|c| c.id == "first").unwrap();
    assert_eq!(folded.merged_ids, ["first", "copy", "elsewhere"]);
    assert_eq!(folded.sources, [ProviderId::Kugou, ProviderId::Lrclib]);

    // Merging the same results again, as a retry does, must not count them twice.
    let mut again = sorted.clone();
    again.push(make("copy", ProviderId::Kugou, base));
    let again = deduplicate_and_sort_candidates(again, &Default::default());
    let folded = again.iter().find(|c| c.id == "first").unwrap();
    assert_eq!(folded.merged_ids, ["first", "copy", "elsewhere"]);
}

#[test]
fn test_regional_errors_are_separated_from_other_failures() {
    use crate::providers::adapters::map_regional_err;
    use crate::providers::http_client::{HttpError, HttpErrorKind};
    let err = |kind, unreachable| HttpError {
        kind,
        message: String::new(),
        unreachable,
    };
    for blocked in [
        err(HttpErrorKind::Status(403), false),
        err(HttpErrorKind::Status(451), false),
        err(HttpErrorKind::ConnectTimeout, true),
    ] {
        assert_eq!(map_regional_err(blocked).0, ProviderErrorCode::RegionBlocked);
    }
    assert_eq!(map_regional_err(err(HttpErrorKind::Status(500), false)).0, ProviderErrorCode::Network);
    assert_eq!(map_regional_err(err(HttpErrorKind::Timeout, false)).0, ProviderErrorCode::Timeout);
    assert_eq!(map_regional_err(err(HttpErrorKind::Blocked, false)).0, ProviderErrorCode::Network);
}
