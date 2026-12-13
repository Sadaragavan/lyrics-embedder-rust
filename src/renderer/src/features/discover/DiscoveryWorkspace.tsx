import { useMemo, useState, type ReactNode } from 'react';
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
  ProviderConfig,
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
  markNotOnYtMusic,
  pruneProviderFromSearch,
  retrySingleProviderSearch,
  searchStore,
  selectCandidateForTrack,
  startTrackSearch,
} from '../../stores/searchStore';
import { addToast, setStudioMode, toggleProvider, uiStore } from '../../stores/uiStore';
import { CandidateInspector } from './CandidateInspector';
import {
  applyCandidateFilters,
  DEFAULT_CANDIDATE_FILTERS,
  type CandidateFilters,
} from './candidateFilters';
import { CollapsibleGroup, CollapsibleRow } from '../common/collapsible';
import { isComingSoon, PROVIDER_LABELS } from '../providers/providerInfo';
import { TYPE_BADGE_CLASS } from './typeBadge';

export interface DiscoveryWorkspaceProps {
  track: TrackInfo;
}

function providerChipTooltip(
  provider: ProviderId,
  result: ProviderSearchResult | undefined,
  opts: {
    enabled: boolean;
    isRunning: boolean;
    hasYoutubeVideoId: boolean;
  },
): string {
  if (!opts.enabled) {
    return 'disabled — click to enable';
  }
  if (
    result?.skippedReason === 'missing_ytm_video' ||
    (provider === 'limusic' && !opts.hasYoutubeVideoId)
  ) {
    return 'Needs a YouTube Music match (click Match on YouTube Music)';
  }
  if (result && !result.ok) {
    if (result.errorCode === 'region_blocked') {
      return `${provider} could not be reached from your network or region.`;
    }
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

const MIN_TYPE_OPTIONS = [
  ['any', 'Any type'],
  ['synced', 'Synced+'],
  ['word', 'Word'],
] as const;

const LAYER_OPTIONS = [
  ['translation', 'Has translation'],
  ['romanization', 'Has romanization'],
] as const;

function FilterToggle({
  pressed,
  label,
  onClick,
  children,
}: {
  pressed: boolean;
  label?: string;
  onClick: () => void;
  children: ReactNode;
}) {
  return (
    <button
      type="button"
      aria-pressed={pressed}
      aria-label={label}
      onClick={onClick}
      className={`rounded-md border px-2 py-0.5 ${
        pressed
          ? 'border-[var(--accent)] bg-[var(--accent-soft)] text-[var(--accent)]'
          : 'border-[var(--border-subtle)] text-[var(--text-secondary)] hover:text-[var(--text-primary)]'
      }`}
    >
      {children}
    </button>
  );
}

/** Says which results a card stands for when identical ones were folded into it. */
function identicalNote(
  card: ProviderSearchCandidate,
  results: readonly ProviderSearchResult[],
): string | null {
  const ids = new Set(card.mergedIds ?? []);
  if (ids.size < 2) return null;
  const parts = results.flatMap((r) => {
    const count = r.candidates.filter((c) => ids.has(c.id)).length;
    if (count === 0) return [];
    return [count > 1 ? `${PROVIDER_LABELS[r.provider]} ×${count}` : PROVIDER_LABELS[r.provider]];
  });
  return parts.length > 0 ? `Identical results: ${parts.join(', ')}` : null;
}

/** Provider search workspace with live status chips, YTM video matching, and candidate layer inspection. */
export function DiscoveryWorkspace({ track }: DiscoveryWorkspaceProps) {
  const searchState = useStore(searchStore, (s) => s.byTrackId[track.id]);
  const allProviders = useStore(uiStore, (s) => s.settings.providers);
  const results = searchState?.results;
  // Switched-on sources with lyrics come first, keeping priority order; switched-off ones are
  // kept apart. ytmusic-search only links videos and Musixmatch is not available yet.
  const { enabledProviders, disabledProviders } = useMemo(() => {
    const listed = allProviders.filter((p) => p.id !== 'ytmusic-search' && !isComingSoon(p.id));
    const rank = (id: ProviderId): number =>
      results?.some((r) => r.provider === id && r.ok && r.candidates.length > 0) ? 0 : 1;
    return {
      enabledProviders: listed.filter((p) => p.enabled).sort((a, b) => rank(a.id) - rank(b.id)),
      disabledProviders: listed.filter((p) => !p.enabled),
    };
  }, [allProviders, results]);
  const notOnYtMusic = useStore(searchStore, (s) => Boolean(s.notOnYtMusic?.[track.id]));

  const [queryOverride, setQueryOverride] = useState('');
  const [bypassCache, setBypassCache] = useState(false);
  const [ytmPicker, setYtmPicker] = useState<{
    trackId: string;
    candidates: ProviderSearchCandidate[];
    /** Set when the Search button opened the list, so a search follows the choice. */
    searchAfter: boolean;
  } | null>(null);
  const picker = ytmPicker?.trackId === track.id ? ytmPicker : null;
  const [ytmLoading, setYtmLoading] = useState(false);

  const merged = searchState?.mergedCandidates ?? [];

  const [filters, setFilters] = useState<CandidateFilters>(DEFAULT_CANDIDATE_FILTERS);
  const [filterTrackId, setFilterTrackId] = useState(track.id);
  if (filterTrackId !== track.id) {
    setFilterTrackId(track.id);
    setFilters(DEFAULT_CANDIDATE_FILTERS);
  }

  const mergedCandidates = searchState?.mergedCandidates;
  const providerOptions = useMemo(
    () => [...new Set((mergedCandidates ?? []).flatMap((c) => c.sources))],
    [mergedCandidates],
  );
  // A picked provider that no longer has candidates stops filtering.
  const activeProviders = useMemo(() => {
    const picked = providerOptions.filter((id) => filters.providers?.has(id));
    return picked.length > 0 ? new Set(picked) : null;
  }, [providerOptions, filters.providers]);
  const filtered = useMemo(
    () =>
      applyCandidateFilters(mergedCandidates ?? [], { ...filters, providers: activeProviders }),
    [mergedCandidates, filters, activeProviders],
  );
  // Derived only: the stored pick is left alone so clearing filters brings it back.
  const selectedCandidate =
    filtered.find((c) => c.id === searchState?.selectedCandidateId) ?? filtered[0] ?? null;
  const instrumentalHit = Boolean(searchState?.results.some((r) => r.instrumentalDetected));

  const toggleFilterProvider = (id: ProviderId): void => {
    const next = new Set(activeProviders ?? []);
    if (!next.delete(id)) next.add(id);
    setFilters((f) => ({ ...f, providers: next.size > 0 ? next : null }));
  };

  const handleToggleProvider = async (id: ProviderId, wasEnabled: boolean): Promise<void> => {
    try {
      await toggleProvider(id);
      if (wasEnabled) pruneProviderFromSearch(track.id, id);
      addToast(
        'info',
        `${id} ${wasEnabled ? 'disabled' : 'enabled'}`,
        wasEnabled ? undefined : 'It will be used on the next search.',
      );
    } catch (err) {
      addToast('error', 'Provider update failed', err instanceof Error ? err.message : String(err));
    }
  };

  const searchNow = (target: TrackInfo = track): void => {
    void startTrackSearch(target, {
      queryText: queryOverride.trim() || undefined,
      bypassCache,
    });
  };

  const findYtmMatch = async (searchAfter: boolean): Promise<void> => {
    setYtmLoading(true);
    setYtmPicker(null);
    try {
      const res = await getElectronApi().searchYtMusicVideoId(track.id, {
        title: queryOverride.trim() || track.metadata.title || track.fileName,
        artist: track.metadata.artist,
        durationSec: track.metadata.durationSec > 0 ? Math.round(track.metadata.durationSec) : undefined,
      });
      if (res.candidates.length > 0) {
        setYtmPicker({ trackId: track.id, candidates: res.candidates, searchAfter });
        return;
      }
      addToast('info', 'No YouTube Music video matches found');
    } catch (err) {
      addToast('error', 'YTM lookup failed', err instanceof Error ? err.message : String(err));
    } finally {
      setYtmLoading(false);
    }
    // Nothing to choose from, so do not hold the search back.
    if (searchAfter) searchNow();
  };

  const runSearch = (): void => {
    if (ytmLoading) return;
    const askForMatch =
      !track.youtubeVideoId &&
      !notOnYtMusic &&
      allProviders.some((p) => p.id === 'limusic' && p.enabled);
    if (askForMatch) {
      void findYtmMatch(true);
      return;
    }
    setYtmPicker(null);
    searchNow();
  };

  const closePicker = (choice: 'close' | 'skip' | 'notListed'): void => {
    const searchAfter = picker?.searchAfter;
    setYtmPicker(null);
    if (choice === 'notListed') markNotOnYtMusic(track.id);
    if (searchAfter && choice !== 'close') searchNow();
  };

  const handleConfirmYtmVideo = async (cand: ProviderSearchCandidate): Promise<void> => {
    const vid = cand.videoId;
    if (!vid) return;
    const searchAfter = picker?.searchAfter;
    try {
      await getElectronApi().confirmYtMusicVideoId(track.id, vid, 'user');
    } catch (err) {
      addToast('error', 'Could not save the match', err instanceof Error ? err.message : String(err));
      return;
    }
    const linked: TrackInfo = {
      ...track,
      youtubeVideoId: vid,
      youtubeMatchConfidence: 'sure',
      youtubeMatchConfirmed: 'user',
    };
    upsertLibraryTrack(linked);
    setYtmPicker(null);
    addToast('success', 'Linked YouTube Music video', vid);
    if (searchAfter) searchNow(linked);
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

  const renderChip = (prov: ProviderConfig): ReactNode => {
    const enabled = prov.enabled;
    const res = enabled ? searchState?.results.find((r) => r.provider === prov.id) : undefined;
    const retrying = searchState?.retryingProvider;
    const isRunning = Boolean(
      enabled && searchState?.searching && (retrying ? retrying === prov.id : !res),
    );
    const neutralSkipped = Boolean(res?.skippedReason);
    const failed = Boolean(res && !res.ok) && !neutralSkipped;
    const hitCount = res?.ok ? res.candidates.length : 0;
    const tooltip = providerChipTooltip(prov.id, res, {
      enabled,
      isRunning,
      hasYoutubeVideoId: Boolean(track.youtubeVideoId),
    });

    return (
      <div
        key={prov.id}
        title={tooltip}
        data-testid={`provider-chip-${prov.id}`}
        className={`inline-flex shrink-0 items-center gap-1 whitespace-nowrap rounded-full border px-2 py-0.5 ${
          !enabled
            ? 'border-dashed border-[var(--border-subtle)] text-[var(--text-muted)]'
            : failed
              ? 'border-[var(--border-strong)] bg-[var(--status-error-soft)] text-[var(--status-error)]'
              : hitCount > 0
                ? 'border-[var(--border-subtle)] bg-[var(--status-ok-soft)] text-[var(--status-ok)]'
                : 'border-[var(--border-subtle)] bg-[var(--bg-elevated)] text-[var(--text-secondary)]'
        }`}
      >
        <button
          type="button"
          aria-pressed={prov.enabled}
          aria-label={`${prov.enabled ? 'Disable' : 'Enable'} ${prov.id}`}
          onClick={() => void handleToggleProvider(prov.id, prov.enabled)}
          className="cursor-pointer hover:underline"
        >
          {prov.id}
        </button>
        {!prov.enabled && <span className="text-[10px]">disabled</span>}
        {isRunning && <RefreshCw className="h-2.5 w-2.5 animate-spin" aria-hidden="true" />}
        {res?.ok && !neutralSkipped && <span className="font-mono text-[10px]">({hitCount})</span>}
        {neutralSkipped && <span className="text-[10px] text-[var(--text-muted)]">skipped</span>}
        {failed && !searchState?.searching && (
          <button
            type="button"
            onClick={() =>
              void retrySingleProviderSearch(track, prov.id, queryOverride.trim() || undefined)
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
  };

  const withLyrics = enabledProviders.filter((p) =>
    results?.some((r) => r.provider === p.id && r.ok && r.candidates.length > 0),
  ).length;
  const activeFilterCount =
    Number(filters.likelyOnly) +
    Number(filters.minLyricType !== 'any') +
    Number(filters.layers !== 'any') +
    (activeProviders?.size ?? 0);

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
              disabled={ytmLoading}
              data-testid="search-lyrics-btn"
              className="inline-flex items-center gap-1.5 rounded-md bg-[var(--accent)] px-3 py-1.5 text-xs font-semibold text-[var(--text-inverse)] hover:bg-[var(--accent-hover)]"
            >
              <Search className="h-3.5 w-3.5" aria-hidden="true" />
              <span>Search Providers</span>
            </button>
          )}

          <button
            type="button"
            onClick={() => void findYtmMatch(false)}
            disabled={ytmLoading}
            title={
              track.youtubeVideoId
                ? `Linked to YouTube Music video ${track.youtubeVideoId}. Limusic looks up lyrics by this ID, and Unison uses it for accuracy. Click to pick another.`
                : 'Find this song on YouTube Music. Limusic needs the match to find lyrics, and it makes Unison more accurate.'
            }
            className="inline-flex items-center gap-1.5 rounded-md border border-[var(--border-strong)] bg-[var(--bg-elevated)] px-2.5 py-1.5 text-xs font-medium text-[var(--text-primary)] hover:bg-[var(--bg-hover)] disabled:opacity-50"
          >
            <Video className="h-3.5 w-3.5 text-[var(--accent)]" aria-hidden="true" />
            <span>
              {track.youtubeVideoId
                ? `YouTube Music: ${track.youtubeVideoId}`
                : 'Match on YouTube Music'}
            </span>
          </button>

          {track.youtubeVideoId && (
            <button
              type="button"
              onClick={() => void handleClearYtmVideo()}
              title="Remove the YouTube Music match"
              aria-label="Clear YTM link"
              className="rounded p-1 text-[var(--text-muted)] hover:text-[var(--status-error)]"
            >
              <X className="h-3.5 w-3.5" aria-hidden="true" />
            </button>
          )}
        </div>

        <CollapsibleRow
          id="discover.sources"
          title="Sources"
          summary={`${enabledProviders.length} on${results?.length ? `, ${withLyrics} with lyrics` : ''}${
            disabledProviders.length ? `, ${disabledProviders.length} off` : ''
          }`}
        >
          {enabledProviders.map(renderChip)}
          {disabledProviders.length > 0 && (
            <CollapsibleGroup
              id="discover.sources.disabled"
              label="Disabled"
              note={String(disabledProviders.length)}
              defaultOpen={false}
            >
              {disabledProviders.map(renderChip)}
            </CollapsibleGroup>
          )}
        </CollapsibleRow>

        {merged.length > 0 && (
          <div role="group" aria-label="Candidate filters">
            <CollapsibleRow
              id="discover.filters"
              title="Filters"
              summary={
                activeFilterCount > 0
                  ? `${activeFilterCount} active, showing ${filtered.length} of ${merged.length}`
                  : `None active, showing all ${merged.length}`
              }
            >
              <CollapsibleGroup id="discover.filters.match" label="Match">
                <FilterToggle
                  pressed={filters.likelyOnly}
                  onClick={() => setFilters((f) => ({ ...f, likelyOnly: !f.likelyOnly }))}
                >
                  Likely only
                </FilterToggle>
              </CollapsibleGroup>
              <CollapsibleGroup id="discover.filters.timing" label="Timing">
                {MIN_TYPE_OPTIONS.map(([value, label]) => (
                  <FilterToggle
                    key={value}
                    pressed={filters.minLyricType === value}
                    onClick={() => setFilters((f) => ({ ...f, minLyricType: value }))}
                  >
                    {label}
                  </FilterToggle>
                ))}
              </CollapsibleGroup>
              <CollapsibleGroup id="discover.filters.layers" label="Layers">
                {LAYER_OPTIONS.map(([value, label]) => (
                  <FilterToggle
                    key={value}
                    pressed={filters.layers === value}
                    onClick={() =>
                      setFilters((f) => ({ ...f, layers: f.layers === value ? 'any' : value }))
                    }
                  >
                    {label}
                  </FilterToggle>
                ))}
              </CollapsibleGroup>
              {providerOptions.length > 1 && (
                <CollapsibleGroup id="discover.filters.source" label="Source">
                  {providerOptions.map((id) => (
                    <FilterToggle
                      key={id}
                      label={`Filter by ${id}`}
                      pressed={Boolean(activeProviders?.has(id))}
                      onClick={() => toggleFilterProvider(id)}
                    >
                      {id}
                    </FilterToggle>
                  ))}
                </CollapsibleGroup>
              )}
            </CollapsibleRow>
          </div>
        )}

        {/* Optional YTM video match chooser */}
        {picker && (
          <div className="rounded-lg border border-[var(--border-strong)] bg-[var(--bg-elevated)] p-2.5 space-y-1.5">
            <div className="flex items-center justify-between text-xs font-semibold text-[var(--text-primary)]">
              <span>Select YouTube Music match (improves Limusic &amp; Unison accuracy)</span>
              <div className="flex items-center gap-3">
                <button
                  type="button"
                  onClick={() => closePicker('notListed')}
                  title="Search without a match and stop asking for this song until the app restarts"
                  className="text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                >
                  Isn’t listed
                </button>
                {picker.searchAfter ? (
                  <button
                    type="button"
                    onClick={() => closePicker('skip')}
                    title="Search without a match this time"
                    className="text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                  >
                    Skip
                  </button>
                ) : (
                  <button
                    type="button"
                    onClick={() => closePicker('close')}
                    className="text-[var(--text-muted)] hover:text-[var(--text-primary)]"
                  >
                    Close
                  </button>
                )}
              </div>
            </div>
            <div className="grid gap-1 max-h-36 overflow-y-auto">
              {picker.candidates.map((c) => (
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
          ) : filtered.length === 0 ? (
            <div className="flex h-40 flex-col items-center justify-center gap-2 text-center text-xs text-[var(--text-muted)]">
              <span>No candidates match the active filters</span>
              <button
                type="button"
                onClick={() => setFilters(DEFAULT_CANDIDATE_FILTERS)}
                className="rounded-md border border-[var(--border-strong)] px-2.5 py-1 font-medium text-[var(--text-primary)] hover:bg-[var(--bg-hover)]"
              >
                Reset filters
              </button>
            </div>
          ) : (
            filtered.map((cand) => {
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
                    <span
                      className={`rounded px-1.5 py-0.5 uppercase font-mono ${TYPE_BADGE_CLASS[cand.lyricType]}`}
                    >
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
                  {identicalNote(cand, results ?? []) && (
                    <div className="mt-1 text-[10px] text-[var(--text-muted)]">
                      {identicalNote(cand, results ?? [])}
                    </div>
                  )}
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
