use std::collections::HashSet;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;

use crate::lyrics::{
    clean_search_title, deduplicate_and_sort_candidates, split_artist_credits, PriorityRanks,
};
use crate::persistence::ResolvedSecrets;
use crate::types::{
    AppSettings, LocalSidecarCandidate, LyricType, ProviderErrorCode, ProviderId,
    ProviderSearchCandidate, ProviderSearchQuery, ProviderSearchResult,
    RetryProviderSearchResponse, SearchLyricsResponse,
};

use super::adapters;
use super::concurrent::{join_in_order, Task};
use super::http_client::ProviderHttpClient;
use super::search_cache::{build_search_cache_key, LyricsSearchCache};

pub struct OrchestratorConfig {
    pub track_id: String,
    pub file_path: Option<String>,
    pub query: ProviderSearchQuery,
    pub settings: AppSettings,
    pub secrets: ResolvedSecrets,
    pub bypass_cache: bool,
    pub cancel_flag: Arc<AtomicBool>,
    pub hold_synced_for_word: bool,
    pub blocked_fingerprints: HashSet<String>,
    pub only_providers: Option<Vec<ProviderId>>,
}

pub fn has_secret_for_provider(id: ProviderId, s: &ResolvedSecrets) -> bool {
    match id {
        ProviderId::Musixmatch => s.musixmatch_token.as_deref().is_some_and(|v| !v.is_empty()),
        ProviderId::Boidu => s.boidu_api_key.as_deref().is_some_and(|v| !v.is_empty()),
        ProviderId::Netease => s.netease_cookie.as_deref().is_some_and(|v| !v.is_empty()),
        ProviderId::YtmusicLyrics | ProviderId::YtmusicSearch => {
            s.yt_music_cookies.as_deref().is_some_and(|v| !v.is_empty())
        }
        _ => false,
    }
}

fn priority_ranks(settings: &AppSettings) -> PriorityRanks {
    settings
        .priority_order
        .iter()
        .enumerate()
        .map(|(i, e)| ((e.provider, e.format), i as u32 + 1))
        .collect()
}

fn rfind_ascii_case_insensitive(haystack: &str, needle: &str) -> Option<usize> {
    let hb = haystack.as_bytes();
    let nb = needle.as_bytes();
    if hb.len() < nb.len() {
        return None;
    }
    let mut i = hb.len() - nb.len();
    loop {
        if hb[i..i + nb.len()].eq_ignore_ascii_case(nb) && haystack.is_char_boundary(i) {
            return Some(i);
        }
        if i == 0 {
            return None;
        }
        i -= 1;
    }
}

/// Right-splits a trailing `" by <artist>"` suffix case-insensitively, so a title that itself
/// contains `" by "` keeps everything before the last separator.
pub fn split_trailing_by_artist(text: &str) -> Option<(String, String)> {
    const NEEDLE: &str = " by ";
    let trimmed = text.trim();
    let idx = rfind_ascii_case_insensitive(trimmed, NEEDLE)?;
    let title = trimmed[..idx].trim();
    let artist = trimmed[idx + NEEDLE.len()..].trim();
    if title.is_empty() || artist.is_empty() {
        return None;
    }
    Some((title.to_string(), artist.to_string()))
}

/// Rewrites a query override only when its trailing artist matches the known track artist, so
/// `"Stand by Me"`, `"Side by Side"` and `"Piece by Piece"` are never split.
pub fn strip_known_artist_suffix(query: &ProviderSearchQuery) -> Option<ProviderSearchQuery> {
    let text = query.query_text.as_deref()?;
    let known = query.artist.trim();
    if known.is_empty() {
        return None;
    }
    let (title, artist) = split_trailing_by_artist(text)?;
    if !artist.eq_ignore_ascii_case(known) {
        return None;
    }
    let mut next = query.clone();
    next.query_text = Some(title);
    Some(next)
}

fn neutral_skip_reason(
    id: ProviderId,
    query: &ProviderSearchQuery,
    secrets: &ResolvedSecrets,
) -> Option<&'static str> {
    match id {
        ProviderId::Musixmatch => {
            if secrets
                .musixmatch_token
                .as_deref()
                .is_some_and(|v| !v.trim().is_empty())
            {
                None
            } else {
                Some("token_required")
            }
        }
        ProviderId::Limusic => {
            if query
                .youtube_video_id
                .as_deref()
                .is_some_and(|v| !v.trim().is_empty())
            {
                None
            } else {
                Some("missing_ytm_video")
            }
        }
        _ => None,
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_provider(
    id: ProviderId,
    query: &ProviderSearchQuery,
    settings: &AppSettings,
    secrets: &ResolvedSecrets,
    http: &ProviderHttpClient,
    cache: &LyricsSearchCache,
    bypass_cache: bool,
    neutral_skips: bool,
) -> ProviderSearchResult {
    let start = Instant::now();

    if neutral_skips {
        if let Some(reason) = neutral_skip_reason(id, query, secrets) {
            return ProviderSearchResult {
                provider: id,
                ok: true,
                candidates: Vec::new(),
                elapsed_ms: start.elapsed().as_millis() as u64,
                error_message: None,
                error_code: None,
                instrumental_detected: None,
                skipped_reason: Some(reason.to_string()),
            };
        }
    }

    let has_secret = has_secret_for_provider(id, secrets);
    let cache_key = build_search_cache_key(id, query, settings.duration_tolerance_sec, has_secret);

    if !bypass_cache {
        if let Some(hit) = cache.get(&cache_key) {
            return ProviderSearchResult {
                provider: id,
                ok: true,
                candidates: hit.candidates,
                elapsed_ms: start.elapsed().as_millis() as u64,
                error_message: None,
                error_code: None,
                instrumental_detected: if hit.instrumental_detected {
                    Some(true)
                } else {
                    None
                },
                skipped_reason: None,
            };
        }
    }

    let timeout_ms = if id == ProviderId::Limusic { 2_000 } else { 10_000 };
    let res = tokio::time::timeout(
        std::time::Duration::from_millis(timeout_ms),
        adapters::dispatch_provider(
            id,
            query,
            settings.duration_tolerance_sec,
            Some(settings.boidu_base_url.as_str()),
            secrets,
            http,
        ),
    )
    .await;

    let elapsed = start.elapsed().as_millis() as u64;
    match res {
        Err(_) => {
            let msg = format!("{} timed out after {}ms.", id.as_str(), timeout_ms);
            crate::logging::warn("provider", &msg);
            ProviderSearchResult {
                provider: id,
                ok: false,
                candidates: Vec::new(),
                elapsed_ms: elapsed,
                error_message: Some(msg),
                error_code: Some(ProviderErrorCode::Timeout),
                instrumental_detected: None,
                skipped_reason: None,
            }
        }
        Ok(Err((code, msg))) => {
            crate::logging::warn("provider", &format!("{} error ({:?}): {}", id.as_str(), code, msg));
            ProviderSearchResult {
                provider: id,
                ok: false,
                candidates: Vec::new(),
                elapsed_ms: elapsed,
                error_message: Some(msg),
                error_code: Some(code),
                instrumental_detected: None,
                skipped_reason: None,
            }
        }
        Ok(Ok((candidates, instrumental))) => {
            cache.set(cache_key, id, candidates.clone(), instrumental);
            ProviderSearchResult {
                provider: id,
                ok: true,
                candidates,
                elapsed_ms: elapsed,
                error_message: None,
                error_code: None,
                instrumental_detected: if instrumental { Some(true) } else { None },
                skipped_reason: None,
            }
        }
    }
}

/// Single explicit provider run (used by the per-provider Retry button); never applies
/// neutral skips, so an unconfigured Musixmatch still reports `AuthRequired`.
pub async fn run_single_provider(
    id: ProviderId,
    query: &ProviderSearchQuery,
    settings: &AppSettings,
    secrets: &ResolvedSecrets,
    http: &ProviderHttpClient,
    cache: &LyricsSearchCache,
    bypass_cache: bool,
) -> ProviderSearchResult {
    run_provider(
        id,
        query,
        settings,
        secrets,
        http,
        cache,
        bypass_cache,
        false,
    )
    .await
}

const MAX_QUERY_VARIANTS: usize = 4;

/// The search keywords an adapter derives from a query: (title, artist).
fn search_keywords(query: &ProviderSearchQuery) -> (String, String) {
    (
        query.query_text.as_deref().unwrap_or(&query.title).trim().to_string(),
        query.artist_text.as_deref().unwrap_or(&query.artist).trim().to_string(),
    )
}

/// Progressively looser rewrites of the search keywords, deduplicated against the original query
/// and each other. `title` and `artist` are never changed, so scoring stays strict.
pub fn query_variants(query: &ProviderSearchQuery) -> Vec<ProviderSearchQuery> {
    let (title, artist) = search_keywords(query);
    let cleaned = clean_search_title(&title);
    let first_credit = split_artist_credits(&artist)
        .into_iter()
        .next()
        .unwrap_or_default();

    let rewrite = |text: &str, artist_text: Option<&str>| {
        let mut next = query.clone();
        next.query_text = Some(text.to_string());
        if let Some(artist_text) = artist_text {
            next.artist_text = Some(artist_text.to_string());
        }
        next
    };
    let proposals = [
        strip_known_artist_suffix(query),
        Some(rewrite(&cleaned, None)),
        Some(rewrite(&cleaned, Some(&first_credit))),
        Some(rewrite(&title, Some(&first_credit))),
        Some(rewrite(&cleaned, Some(""))),
    ];

    let mut seen = vec![search_keywords(query)];
    let mut variants = Vec::new();
    for next in proposals.into_iter().flatten() {
        let keywords = search_keywords(&next);
        if keywords.0.is_empty() || seen.contains(&keywords) {
            continue;
        }
        seen.push(keywords);
        variants.push(next);
        if variants.len() == MAX_QUERY_VARIANTS {
            break;
        }
    }
    variants
}

/// What actually reaches a provider from a query, so identical requests are not repeated.
/// Unison and Boidu ignore `artist_text`; Limusic ignores both overrides.
fn request_identity(id: ProviderId, query: &ProviderSearchQuery) -> (String, String) {
    let (title, artist) = search_keywords(query);
    match id {
        ProviderId::Unison | ProviderId::Boidu => (title, query.artist.trim().to_string()),
        ProviderId::Limusic => (query.title.clone(), query.artist.clone()),
        _ => (title, artist),
    }
}

fn retain_unblocked(result: &mut ProviderSearchResult, blocked: &HashSet<String>) {
    if !blocked.is_empty() {
        result.candidates.retain(|c| {
            c.raw_lyrics.trim().is_empty()
                || !blocked.contains(&crate::lyrics::compute_lyric_fingerprint(&c.raw_lyrics))
        });
    }
}

/// Retries providers that answered "no results" with looser keywords. Providers that failed or
/// were skipped are never retried. Returns `false` when canceled.
async fn run_variant_passes<F>(
    cfg: &OrchestratorConfig,
    results: &mut [ProviderSearchResult],
    cache: &LyricsSearchCache,
    http: &ProviderHttpClient,
    on_provider_result: &F,
) -> bool
where
    F: Fn(ProviderSearchResult) + Send + Sync,
{
    // Batch already has what it wants once a likely word-timed match exists.
    if cfg.hold_synced_for_word
        && results
            .iter()
            .flat_map(|r| &r.candidates)
            .any(|c| c.likely_match && c.lyric_type == LyricType::Word)
    {
        return true;
    }

    let variants = query_variants(&cfg.query);
    // Sources are independent; each still works through its own rewrites one by one.
    let retries: Vec<Task<'_, ()>> = results
        .iter_mut()
        .filter(|r| r.ok && r.candidates.is_empty() && r.skipped_reason.is_none())
        .map(|result| -> Task<'_, ()> {
            Box::pin(retry_with_variants(
                cfg,
                &variants,
                result,
                cache,
                http,
                on_provider_result,
            ))
        })
        .collect();
    join_in_order(retries).await;
    !cfg.cancel_flag.load(Ordering::SeqCst)
}

async fn retry_with_variants<F>(
    cfg: &OrchestratorConfig,
    variants: &[ProviderSearchQuery],
    result: &mut ProviderSearchResult,
    cache: &LyricsSearchCache,
    http: &ProviderHttpClient,
    on_provider_result: &F,
) where
    F: Fn(ProviderSearchResult) + Send + Sync,
{
    let id = result.provider;
    let mut sent = vec![request_identity(id, &cfg.query)];
    for variant in variants {
        if cfg.cancel_flag.load(Ordering::SeqCst) {
            return;
        }
        let identity = request_identity(id, variant);
        if sent.contains(&identity) {
            continue;
        }
        sent.push(identity);

        let mut next = run_provider(
            id,
            variant,
            &cfg.settings,
            &cfg.secrets,
            http,
            cache,
            cfg.bypass_cache,
            cfg.only_providers.is_none(),
        )
        .await;
        // A failure or skip ends this provider's loop and keeps its first answer.
        if !next.ok || next.skipped_reason.is_some() {
            return;
        }
        retain_unblocked(&mut next, &cfg.blocked_fingerprints);
        if !next.candidates.is_empty() {
            on_provider_result(next.clone());
            *result = next;
            return;
        }
    }
}

/// Re-ranks a single-provider retry together with the candidates already on screen, applying the
/// removed-lyrics blacklist to both.
pub fn merge_retry_result(
    mut result: ProviderSearchResult,
    mut existing: Vec<ProviderSearchCandidate>,
    settings: &AppSettings,
    blocked: &HashSet<String>,
) -> RetryProviderSearchResponse {
    retain_unblocked(&mut result, blocked);
    existing.retain(|c| {
        c.raw_lyrics.trim().is_empty()
            || !blocked.contains(&crate::lyrics::compute_lyric_fingerprint(&c.raw_lyrics))
    });
    // Existing entries go first so their accumulated `sources` survive deduplication.
    existing.extend(result.candidates.iter().cloned());
    RetryProviderSearchResponse {
        merged_candidates: deduplicate_and_sort_candidates(existing, &priority_ranks(settings)),
        result,
    }
}

struct PassOutcome {
    results: Vec<ProviderSearchResult>,
    canceled: bool,
}

async fn run_and_report<F>(
    id: ProviderId,
    cfg: &OrchestratorConfig,
    cache: &LyricsSearchCache,
    http: &ProviderHttpClient,
    on_provider_result: &F,
) -> ProviderSearchResult
where
    F: Fn(ProviderSearchResult) + Send + Sync,
{
    let mut res = run_provider(
        id,
        &cfg.query,
        &cfg.settings,
        &cfg.secrets,
        http,
        cache,
        cfg.bypass_cache,
        cfg.only_providers.is_none(),
    )
    .await;
    retain_unblocked(&mut res, &cfg.blocked_fingerprints);
    on_provider_result(res.clone());
    res
}

async fn run_provider_pass<F>(
    cfg: &OrchestratorConfig,
    ordered_providers: &[ProviderId],
    cache: &LyricsSearchCache,
    http: &ProviderHttpClient,
    on_provider_result: &F,
) -> PassOutcome
where
    F: Fn(ProviderSearchResult) + Send + Sync,
{
    let mut results = Vec::new();

    // A search on screen wants every source, so nothing is gained by asking in turn.
    if !cfg.hold_synced_for_word && !cfg.cancel_flag.load(Ordering::SeqCst) {
        let searches = ordered_providers
            .iter()
            .map(|&id| -> Task<'_, ProviderSearchResult> {
                Box::pin(run_and_report(id, cfg, cache, http, on_provider_result))
            })
            .collect();
        results = join_in_order(searches).await;
        return PassOutcome {
            results,
            canceled: cfg.cancel_flag.load(Ordering::SeqCst),
        };
    }

    // Batch asks in priority order so that it can stop as soon as it has enough.
    for (idx, &pid) in ordered_providers.iter().enumerate() {
        if cfg.cancel_flag.load(Ordering::SeqCst) {
            return PassOutcome {
                results,
                canceled: true,
            };
        }

        let res = run_and_report(pid, cfg, cache, http, on_provider_result).await;
        let found_word = res
            .candidates
            .iter()
            .any(|c| c.likely_match && c.lyric_type == LyricType::Word);
        let found_synced = res
            .candidates
            .iter()
            .any(|c| c.likely_match && matches!(c.lyric_type, LyricType::Synced | LyricType::Word));

        results.push(res);

        // Stop at a word match. With only a line-synced one, keep asking only while a
        // source that can give word timings is still to come.
        if found_word {
            break;
        }
        if found_synced
            && !ordered_providers[idx + 1..]
                .iter()
                .any(|p| p.supports_word())
        {
            break;
        }
    }

    PassOutcome {
        results,
        canceled: false,
    }
}

pub async fn search_track_with_priority<F>(
    cfg: OrchestratorConfig,
    cache: &LyricsSearchCache,
    http: &ProviderHttpClient,
    on_provider_result: F,
) -> SearchLyricsResponse
where
    F: Fn(ProviderSearchResult) + Send + Sync,
{
    let local_sidecar: Option<LocalSidecarCandidate> = if cfg.settings.include_local_sidecar {
        cfg.file_path
            .as_deref()
            .and_then(|fp| adapters::local_sidecar::read_local_sidecar(Path::new(fp)))
    } else {
        None
    };

    let explicit_providers = cfg.only_providers.is_some();
    let mut ordered_providers: Vec<ProviderId> = cfg
        .settings
        .providers
        .iter()
        .filter(|p| p.enabled)
        .filter(|p| {
            cfg.only_providers
                .as_ref()
                .is_none_or(|allowed| allowed.contains(&p.id))
        })
        .map(|p| p.id)
        .filter(|id| explicit_providers || *id != ProviderId::YtmusicSearch)
        .collect();

    if let Some(ref only) = cfg.only_providers {
        for p in only {
            if !ordered_providers.contains(p) {
                ordered_providers.push(*p);
            }
        }
    }

    let first_pass =
        run_provider_pass(&cfg, &ordered_providers, cache, http, &on_provider_result).await;
    let mut results = first_pass.results;
    let completed = !first_pass.canceled
        && run_variant_passes(&cfg, &mut results, cache, http, &on_provider_result).await;
    if !completed {
        return SearchLyricsResponse {
            track_id: cfg.track_id,
            request_id: String::new(),
            results,
            merged_candidates: Vec::new(),
            local_sidecar,
            canceled: Some(true),
        };
    }

    let all_candidates: Vec<ProviderSearchCandidate> = results
        .iter()
        .filter(|r| r.ok)
        .flat_map(|r| r.candidates.clone())
        .filter(|c| {
            explicit_providers
                || (c.provider != ProviderId::YtmusicSearch && c.lyric_type != LyricType::Empty)
        })
        .collect();
    let merged = deduplicate_and_sort_candidates(all_candidates, &priority_ranks(&cfg.settings));

    SearchLyricsResponse {
        track_id: cfg.track_id,
        request_id: String::new(),
        results,
        merged_candidates: merged,
        local_sidecar,
        canceled: None,
    }
}
