import { useMemo, useState } from 'react';
import {
  AlertCircle,
  Ban,
  CheckCircle2,
  FileText,
  RefreshCw,
  Search,
  Video,
  X,
} from 'lucide-react';
import { parseLyrics } from '../../../../shared/lyrics';
import type {
  ProviderId,
  ProviderSearchCandidate,
  ProviderSearchResult,
  TrackInfo,
} from '../../../../shared/types';
import { draftAutosaver } from '../../services/draftAutosaver';
import { getElectronApi } from '../../services/electronBridge';
import { useStore } from '../../stores/createStore';
import { updateTrackLyrics } from '../../stores/editorStore';
import { upsertLibraryTrack } from '../../stores/libraryStore';
import {
  blacklistCandidate,
  cancelTrackSearch,
  retrySingleProviderSearch,
  searchStore,
  selectCandidateForTrack,
  startTrackSearch,
} from '../../stores/searchStore';
import { addToast, setStudioMode, uiStore } from '../../stores/uiStore';
import { CandidateInspector } from './CandidateInspector';

export interface DiscoveryWorkspaceProps {
  track: TrackInfo;
}

function providerChipTooltip(
  provider: ProviderId,
  result: ProviderSearchResult | undefined,
  opts: { isRunning: boolean; hasMusixmatchToken: boolean; hasYoutubeVideoId: boolean },
): string {
  if (
    result?.skippedReason === 'token_required' ||
    (provider === 'musixmatch' && !opts.hasMusixmatchToken)
  ) {
    return 'Sign in via Settings to enable Musixmatch';
  }
  if (
    result?.skippedReason === 'missing_ytm_video' ||
    (provider === 'limusic' && !opts.hasYoutubeVideoId)
  ) {
    return 'Needs linked YTM video (click Link YTM Video)';
  }
  if (result && !result.ok) {
    if (result.errorCode === 'timeout') {
      return `${provider} timed out — the host may be unreachable. Click Retry to try again.`;
    }
    if (result.errorCode === 'network') {
      return `${provider} could not be reached — it may be blocked or offline. Click Retry to try again.`;
    }
    return `${result.errorMessage ?? result.errorCode ?? 'Provider failed'} — click Retry to try again.`;
  }
  if (opts.isRunning) {
    return `Searching ${provider}…`;
  }
  if (result?.ok && result.candidates.length === 0) {
    return `${provider} returned no matches for this track`;
  }
  if (result?.ok) {
    return `${provider} returned ${result.candidates.length} candidate(s)`;
  }
  return `${provider} has not run yet`;
}

/** Provider search workspace with live status chips, YTM video matching, and candidate layer inspection. */
export function DiscoveryWorkspace({ track }: DiscoveryWorkspaceProps) {
  const searchState = useStore(searchStore, (s) => s.byTrackId[track.id]);
  const allProviders = useStore(uiStore, (s) => s.settings.providers);
  const hasMusixmatchToken = useStore(uiStore, (s) => s.settings.hasMusixmatchToken);
  const enabledProviders = useMemo(
    () => allProviders.filter((p) => p.enabled),
    [allProviders],
  );

  const [queryOverride, setQueryOverride] = useState('');
  const [bypassCache, setBypassCache] = useState(false);
  const [ytmCandidates, setYtmCandidates] = useState<ProviderSearchCandidate[]>([]);
  const [ytmLoading, setYtmLoading] = useState(false);

  const merged = searchState?.mergedCandidates ?? [];
  const selectedCandidate =
    merged.find((c) => c.id === searchState?.selectedCandidateId) ?? merged[0] ?? null;
  const instrumentalHit = Boolean(searchState?.results.some((r) => r.instrumentalDetected));

  const runSearch = (): void => {
    void startTrackSearch(track, {
      queryText: queryOverride.trim() || undefined,
      bypassCache,
    });
  };

  const handleFindYtmMatch = async (): Promise<void> => {
    setYtmLoading(true);
    try {
      const res = await getElectronApi().searchYtMusicVideoId(track.id, {
        title: queryOverride.trim() || track.metadata.title || track.fileName,
        artist: track.metadata.artist,
        durationSec: track.metadata.durationSec > 0 ? Math.round(track.metadata.durationSec) : undefined,
      });
      setYtmCandidates(res.candidates);
      if (res.candidates.length === 0) {
        addToast('info', 'No YouTube Music video matches found');
      }
    } catch (err) {
      addToast('error', 'YTM lookup failed', err instanceof Error ? err.message : String(err));
    } finally {
      setYtmLoading(false);
    }
  };

  const handleConfirmYtmVideo = async (cand: ProviderSearchCandidate): Promise<void> => {
    const vid = cand.videoId;
    if (!vid) return;
    await getElectronApi().confirmYtMusicVideoId(track.id, vid, 'user');
    upsertLibraryTrack({
      ...track,
      youtubeVideoId: vid,
      youtubeMatchConfidence: 'sure',
      youtubeMatchConfirmed: 'user',
    });
    setYtmCandidates([]);
    addToast('success', 'Linked YouTube Music video', vid);
  };

  const handleClearYtmVideo = async (): Promise<void> => {
    await getElectronApi().clearYtMusicVideoId(track.id);
    upsertLibraryTrack({
      ...track,
      youtubeVideoId: undefined,
      youtubeMatchConfidence: null,
      youtubeMatchConfirmed: null,
    });
    addToast('info', 'Cleared YouTube Music video link');
  };

  const handleApplySidecar = (): void => {
    if (!searchState?.localSidecar) return;
    updateTrackLyrics(track, searchState.localSidecar.rawLyrics, {
      lineRoles: searchState.localSidecar.lineRoles,
      pushHistory: true,
    });
    draftAutosaver.scheduleTrackSave(track.id);
    addToast('success', 'Applied local .lrc sidecar');
    setStudioMode('timeline');
  };

  return (
    <section
      aria-label="Discover Lyrics"
      data-testid="discovery-workspace"
      className="flex h-full flex-col overflow-hidden bg-[var(--bg-app)]"
    >
      {/* Search Controls Header */}
      <div className="space-y-2.5 border-b border-[var(--border-subtle)] bg-[var(--bg-surface)] px-4 py-3">
        <div className="flex flex-wrap items-center gap-2">
          <div className="relative flex-1 min-w-[200px]">
            <Search
              className="pointer-events-none absolute left-2.5 top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-[var(--text-muted)]"
              aria-hidden="true"
            />
            <input
              type="text"
              value={queryOverride}
              onChange={(e) => setQueryOverride(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === 'Enter') runSearch();
              }}
              placeholder={`${track.metadata.title || track.fileName} — override search query...`}
              aria-label="Search query override"
              className="w-full rounded-md border border-[var(--border-subtle)] bg-[var(--bg-input)] py-1.5 pl-8 pr-3 text-xs text-[var(--text-primary)] placeholder:text-[var(--text-muted)] focus:border-[var(--border-focus)] focus:outline-none"
            />
          </div>

          <label className="flex items-center gap-1.5 text-xs text-[var(--text-secondary)] cursor-pointer">
            <input
              type="checkbox"
              checked={bypassCache}
              onChange={(e) => setBypassCache(e.target.checked)}
              className="h-3.5 w-3.5 accent-[var(--accent)]"
            />
            <span>Fresh</span>
          </label>

          {searchState?.searching ? (
            <button
              type="button"
              onClick={() => void cancelTrackSearch(track.id)}
              className="inline-flex items-center gap-1.5 rounded-md bg-[var(--status-error-soft)] px-3 py-1.5 text-xs font-semibold text-[var(--status-error)] hover:opacity-90"
            >
              <X className="h-3.5 w-3.5" aria-hidden="true" />
              <span>Cancel</span>
            </button>
          ) : (
            <button
              type="button"
              onClick={runSearch}
              data-testid="search-lyrics-btn"
              className="inline-flex items-center gap-1.5 rounded-md bg-[var(--accent)] px-3 py-1.5 text-xs font-semibold text-[var(--text-inverse)] hover:bg-[var(--accent-hover)]"
            >
              <Search className="h-3.5 w-3.5" aria-hidden="true" />
              <span>Search Providers</span>
            </button>
          )}

          <button
            type="button"
            onClick={() => void handleFindYtmMatch()}
            disabled={ytmLoading}
            className="inline-flex items-center gap-1.5 rounded-md border border-[var(--border-strong)] bg-[var(--bg-elevated)] px-2.5 py-1.5 text-xs font-medium text-[var(--text-primary)] hover:bg-[var(--bg-hover)] disabled:opacity-50"
          >
            <Video className="h-3.5 w-3.5 text-[var(--accent)]" aria-hidden="true" />
            <span>{track.youtubeVideoId ? `YTM: ${track.youtubeVideoId}` : 'Link YTM Video'}</span>
          </button>

          {track.youtubeVideoId && (
            <button
              type="button"
              onClick={() => void handleClearYtmVideo()}
              title="Clear linked YTM video ID"
              aria-label="Clear YTM link"
              className="rounded p-1 text-[var(--text-muted)] hover:text-[var(--status-error)]"
            >
              <X className="h-3.5 w-3.5" aria-hidden="true" />
            </button>
          )}
        </div>

        {/* Provider Live Status Strip */}
        {enabledProviders.length > 0 && (
          <div className="flex flex-wrap items-center gap-1.5 text-[11px]">
            {enabledProviders.map((prov) => {
              const res = searchState?.results.find((r) => r.provider === prov.id);
              const isRunning = Boolean(searchState?.searching && !res);
              const rawFailed = Boolean(res && !res.ok);
              const neutralSkipped =
                res?.skippedReason === 'token_required' ||
                (prov.id === 'musixmatch' && !hasMusixmatchToken);
              const failed = rawFailed && !neutralSkipped;
              const hitCount = res?.ok ? res.candidates.length : 0;
              const tooltip = providerChipTooltip(prov.id, res, {
                isRunning,
                hasMusixmatchToken,
                hasYoutubeVideoId: Boolean(track.youtubeVideoId),
              });

              return (
                <div
                  key={prov.id}
                  title={tooltip}
                  data-testid={`provider-chip-${prov.id}`}
                  className={`inline-flex items-center gap-1 rounded-full border px-2 py-0.5 ${
                    failed
                      ? 'border-[var(--border-strong)] bg-[var(--status-error-soft)] text-[var(--status-error)]'
                      : hitCount > 0
                        ? 'border-[var(--border-subtle)] bg-[var(--status-ok-soft)] text-[var(--status-ok)]'
                        : 'border-[var(--border-subtle)] bg-[var(--bg-elevated)] text-[var(--text-secondary)]'
                  }`}
                >
                  <span>{prov.id}</span>
                  {isRunning && <RefreshCw className="h-2.5 w-2.5 animate-spin" aria-hidden="true" />}
                  {res?.ok && <span className="font-mono text-[10px]">({hitCount})</span>}
                  {neutralSkipped && !res?.ok && (
                    <span className="text-[10px] text-[var(--text-muted)]">skipped</span>
                  )}
                  {failed && (
                    <button
                      type="button"
                      onClick={() =>
                        void retrySingleProviderSearch(
                          track,
                          prov.id,
                          queryOverride.trim() || undefined,
                        )
                      }
                      title={res?.errorMessage ?? res?.errorCode ?? 'Retry'}
                      aria-label={`Retry ${prov.id}`}
                      className="ml-0.5 hover:underline"
                    >
                      Retry
                    </button>
                  )}
                </div>
              );
            })}
          </div>
        )}

        {/* Optional YTM video match chooser */}
        {ytmCandidates.length > 0 && (
          <div className="rounded-lg border border-[var(--border-strong)] bg-[var(--bg-elevated)] p-2.5 space-y-1.5">
            <div className="flex items-center justify-between text-xs font-semibold text-[var(--text-primary)]">
              <span>Select YouTube Music match (improves Limusic &amp; Unison accuracy)</span>
              <button
                type="button"
                onClick={() => setYtmCandidates([])}
                className="text-[var(--text-muted)] hover:text-[var(--text-primary)]"
              >
                Close
              </button>
            </div>
            <div className="grid gap-1 max-h-36 overflow-y-auto">
              {ytmCandidates.map((c) => (
                <div
                  key={c.id}
                  className="flex items-center justify-between rounded bg-[var(--bg-surface)] px-2.5 py-1.5 text-xs"
                >
                  <div className="min-w-0">
                    <div className="truncate font-medium text-[var(--text-primary)]">
                      {c.title} — {c.artist}
                    </div>
                    <div className="text-[11px] text-[var(--text-secondary)]">
                      ID: {c.videoId} · {c.durationSec ?? '?'}s {c.checkReasons.join(' · ')}
                    </div>
                  </div>
                  <button
                    type="button"
                    onClick={() => void handleConfirmYtmVideo(c)}
                    className="ml-2 shrink-0 rounded bg-[var(--accent)] px-2.5 py-1 text-[11px] font-semibold text-[var(--text-inverse)]"
                  >
                    Use Match
                  </button>
                </div>
              ))}
            </div>
          </div>
        )}

        {/* Instrumental or Sidecar Banners */}
        {instrumentalHit && (
          <div className="flex items-center gap-2 rounded-lg bg-[var(--status-warn-soft)] px-3 py-1.5 text-xs text-[var(--status-warn)]">
            <AlertCircle className="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
            <span>At least one provider flagged this track as instrumental.</span>
          </div>
        )}

        {searchState?.localSidecar && (
          <div className="flex items-center justify-between rounded-lg bg-[var(--accent-soft)] px-3 py-1.5 text-xs text-[var(--accent)]">
            <div className="flex items-center gap-2">
              <FileText className="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
              <span>Local .lrc sidecar found ({parseLyrics(searchState.localSidecar.rawLyrics).type})</span>
            </div>
            <button
              type="button"
              onClick={handleApplySidecar}
              className="rounded bg-[var(--accent)] px-2 py-0.5 text-[11px] font-semibold text-[var(--text-inverse)]"
            >
              Load Sidecar
            </button>
          </div>
        )}
      </div>

      {/* Results Split View */}
      <div className="grid min-h-0 flex-1 grid-cols-1 md:grid-cols-12 overflow-hidden">
        <div className="md:col-span-5 overflow-y-auto border-r border-[var(--border-subtle)] p-3 space-y-2">
          {merged.length === 0 ? (
            <div className="flex h-40 flex-col items-center justify-center text-center text-xs text-[var(--text-muted)]">
              {searchState?.searching
                ? 'Searching enabled providers...'
                : 'Click Search Providers to look up lyrics.'}
            </div>
          ) : (
            merged.map((cand) => {
              const selected = selectedCandidate?.id === cand.id;
              return (
                <div
                  key={cand.id}
                  data-testid={`candidate-card-${cand.id}`}
                  onClick={() => selectCandidateForTrack(track.id, cand.id)}
                  className={`cursor-pointer rounded-lg border p-2.5 transition ${
                    selected
                      ? 'border-[var(--accent)] bg-[var(--bg-active)]'
                      : 'border-[var(--border-subtle)] bg-[var(--bg-surface)] hover:border-[var(--border-strong)]'
                  }`}
                >
                  <div className="flex items-start justify-between gap-2">
                    <div className="min-w-0">
                      <div className="flex items-center gap-1.5">
                        {cand.likelyMatch ? (
                          <CheckCircle2
                            className="h-3.5 w-3.5 shrink-0 text-[var(--status-ok)]"
                            aria-hidden="true"
                          />
                        ) : (
                          <AlertCircle
                            className="h-3.5 w-3.5 shrink-0 text-[var(--status-warn)]"
                            aria-hidden="true"
                          />
                        )}
                        <span className="truncate text-xs font-semibold text-[var(--text-primary)]">
                          {cand.title}
                        </span>
                      </div>
                      <div className="mt-0.5 truncate text-[11px] text-[var(--text-secondary)]">
                        {cand.artist}
                      </div>
                    </div>

                    <button
                      type="button"
                      onClick={(e) => {
                        e.stopPropagation();
                        void blacklistCandidate(track.id, cand);
                      }}
                      title="Remove candidate from results (adds to Removed blacklist)"
                      aria-label={`Remove ${cand.title}`}
                      className="shrink-0 rounded p-1 text-[var(--text-muted)] hover:bg-[var(--status-error-soft)] hover:text-[var(--status-error)]"
                    >
                      <Ban className="h-3.5 w-3.5" aria-hidden="true" />
                    </button>
                  </div>

                  <div className="mt-2 flex flex-wrap items-center gap-1 text-[10px]">
                    <span className="rounded bg-[var(--bg-elevated)] px-1.5 py-0.5 font-medium text-[var(--text-primary)]">
                      {cand.attribution?.displayName ?? cand.provider}
                    </span>
                    <span className="rounded bg-[var(--accent-soft)] px-1.5 py-0.5 uppercase font-mono text-[var(--accent)]">
                      {cand.lyricType}
                    </span>
                    {cand.hasTranslation && (
                      <span className="rounded bg-[var(--status-ok-soft)] px-1.5 py-0.5 text-[var(--status-ok)]">
                        +Trans
                      </span>
                    )}
                    {cand.hasRomanization && (
                      <span className="rounded bg-[var(--status-warn-soft)] px-1.5 py-0.5 text-[var(--status-warn)]">
                        +Roma
                      </span>
                    )}
                    {cand.checkReasons.slice(0, 2).map((r) => (
                      <span
                        key={r}
                        className="rounded bg-[var(--status-warn-soft)] px-1.5 py-0.5 text-[var(--status-warn)]"
                      >
                        {r}
                      </span>
                    ))}
                  </div>
                </div>
              );
            })
          )}
        </div>

        <div className="md:col-span-7 overflow-hidden">
          {selectedCandidate ? (
            <CandidateInspector track={track} candidate={selectedCandidate} />
          ) : (
            <div className="flex h-full items-center justify-center text-xs text-[var(--text-muted)]">
              Select a candidate to inspect its layers and preview.
            </div>
          )}
        </div>
      </div>
    </section>
  );
}
