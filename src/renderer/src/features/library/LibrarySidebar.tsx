import { useMemo, useRef } from 'react';
import { useVirtualizer } from '@tanstack/react-virtual';
import {
  CheckSquare,
  FolderPlus,
  RefreshCw,
  Search,
  X,
} from 'lucide-react';
import { isMultiLayerDocument } from '../../../../shared/lyrics';
import type { TrackInfo, TrackStatusFilter } from '../../../../shared/types';
import { audioEngine } from '../../services/audioEngine';
import { useStore } from '../../stores/createStore';
import { editorStore, ensureTrackEditorSession } from '../../stores/editorStore';
import {
  addFolderViaDialog,
  clearBatchChecks,
  filterLibraryTracks,
  libraryStore,
  removeFolderByPath,
  rescanLibrary,
  selectTrack,
  setLibrarySearchFilter,
  setLibraryStatusFilter,
  setTracksChecked,
  toggleTrackBatchCheck,
} from '../../stores/libraryStore';
import { playerStore } from '../../stores/playerStore';
import { setActivityTab, toggleBatchCheckboxes, uiStore } from '../../stores/uiStore';
import { TrackListItem } from './TrackListItem';

const STATUS_TABS: ReadonlyArray<{ id: TrackStatusFilter; label: string }> = [
  { id: 'all', label: 'All' },
  { id: 'missing', label: 'Missing' },
  { id: 'word', label: 'Word' },
  { id: 'synced', label: 'Synced' },
  { id: 'plain', label: 'Plain' },
  { id: 'sidecar', label: 'Sidecar' },
  { id: 'draft', label: 'Draft' },
  { id: 'role_alert', label: 'Roles!' },
];

/** Resizable/scrollable left library browser with virtualized track list and batch selection controls. */
export function LibrarySidebar() {
  const lib = useStore(libraryStore);
  const draftsByTrackId = useStore(editorStore, (s) => s.draftsByTrackId);
  const sessionsByTrackId = useStore(editorStore, (s) => s.sessionsByTrackId);
  const activePlayerTrackId = useStore(playerStore, (s) => s.activeTrackId);
  const isPlaying = useStore(playerStore, (s) => s.isPlaying);
  const showCheckboxes = useStore(uiStore, (s) => s.batchCheckboxesVisible);

  const dirtyOrDraftIds = useMemo(() => {
    const ids = new Set<string>(Object.keys(draftsByTrackId));
    for (const [id, sess] of Object.entries(sessionsByTrackId)) {
      if (sess.dirty) ids.add(id);
    }
    return ids;
  }, [draftsByTrackId, sessionsByTrackId]);

  const filteredTracks = useMemo(
    () =>
      filterLibraryTracks(
        lib.tracks,
        lib.searchFilterText,
        lib.statusFilter,
        dirtyOrDraftIds,
      ),
    [lib.tracks, lib.searchFilterText, lib.statusFilter, dirtyOrDraftIds],
  );

  const scrollContainerRef = useRef<HTMLDivElement | null>(null);
  const virtualizer = useVirtualizer({
    count: filteredTracks.length,
    getScrollElement: () => scrollContainerRef.current,
    estimateSize: () => 60,
    overscan: 8,
    initialRect: { width: 280, height: 600 },
    observeElementRect: (_instance, cb) => {
      const el = scrollContainerRef.current;
      const emit = (): void => {
        const rect = el?.getBoundingClientRect();
        cb(
          rect && rect.height > 0
            ? { width: rect.width, height: rect.height }
            : { width: 280, height: 600 },
        );
      };
      emit();
      if (!el || typeof ResizeObserver === 'undefined') {
        return undefined;
      }
      const ro = new ResizeObserver(emit);
      ro.observe(el);
      return () => ro.disconnect();
    },
  });

  const handleSelectTrack = (track: TrackInfo): void => {
    selectTrack(track.id);
    // Return to Studio without touching `studioMode`, so the last view is restored.
    if (uiStore.getState().activityTab !== 'studio') {
      setActivityTab('studio');
    }
    ensureTrackEditorSession(track);
    void audioEngine.loadTrack(track, false);
  };

  const handleDoublePlay = (track: TrackInfo): void => {
    selectTrack(track.id);
    ensureTrackEditorSession(track);
    void audioEngine.playTrack(track);
  };

  const virtualItems = virtualizer.getVirtualItems();

  return (
    <aside
      aria-label="Music Library"
      className="flex w-[280px] lg:w-[308px] shrink-0 flex-col border-r border-[var(--border-subtle)] bg-[var(--bg-surface)]"
      data-testid="library-sidebar"
    >
      {/* Header actions */}
      <div className="flex items-center justify-between gap-2 border-b border-[var(--border-subtle)] px-3 py-2.5">
        <div className="flex items-center gap-1.5">
          <span className="text-xs font-semibold uppercase tracking-wider text-[var(--text-secondary)]">
            Library
          </span>
          <span className="rounded-full bg-[var(--bg-elevated)] px-1.5 py-0.5 text-[10px] font-mono text-[var(--text-muted)]">
            {lib.tracks.length}
          </span>
        </div>

        <div className="flex items-center gap-1">
          <button
            type="button"
            onClick={() => void addFolderViaDialog()}
            disabled={lib.scanning}
            title="Add Music Folder"
            aria-label="Add Folder"
            className="inline-flex items-center gap-1 rounded-md bg-[var(--accent-soft)] px-2 py-1 text-xs font-medium text-[var(--accent)] transition hover:bg-[var(--accent)] hover:text-[var(--text-inverse)] disabled:opacity-50"
          >
            <FolderPlus className="h-3.5 w-3.5" aria-hidden="true" />
            <span>Folder</span>
          </button>

          <button
            type="button"
            onClick={(e) => void rescanLibrary(e.shiftKey)}
            disabled={lib.scanning || lib.folders.length === 0}
            title="Rescan library (Shift+Click for full rescan)"
            aria-label="Rescan Library"
            className="flex h-7 w-7 items-center justify-center rounded-md text-[var(--text-secondary)] transition hover:bg-[var(--bg-hover)] hover:text-[var(--text-primary)] disabled:opacity-40"
          >
            <RefreshCw
              className={`h-3.5 w-3.5 ${lib.scanning ? 'animate-spin' : ''}`}
              aria-hidden="true"
            />
          </button>

          <button
            type="button"
            onClick={toggleBatchCheckboxes}
            aria-pressed={showCheckboxes}
            title="Toggle multi-select checkboxes for Batch"
            aria-label="Toggle Multi-Select"
            className={`flex h-7 w-7 items-center justify-center rounded-md transition ${
              showCheckboxes
                ? 'bg-[var(--accent-soft)] text-[var(--accent)]'
                : 'text-[var(--text-secondary)] hover:bg-[var(--bg-hover)] hover:text-[var(--text-primary)]'
            }`}
          >
            <CheckSquare className="h-3.5 w-3.5" aria-hidden="true" />
          </button>
        </div>
      </div>

      {/* Folder pills */}
      {lib.folders.length > 0 && (
        <div className="flex flex-wrap gap-1 border-b border-[var(--border-subtle)] px-3 py-1.5">
          {lib.folders.map((folder) => {
            const shortName = folder.split(/[\\/]/).filter(Boolean).pop() || folder;
            return (
              <span
                key={folder}
                title={folder}
                className="inline-flex max-w-full items-center gap-1 rounded bg-[var(--bg-elevated)] px-1.5 py-0.5 text-[10px] text-[var(--text-secondary)]"
              >
                <span className="truncate max-w-[160px]">{shortName}</span>
                <button
                  type="button"
                  onClick={() => void removeFolderByPath(folder)}
                  aria-label={`Remove folder ${shortName}`}
                  className="text-[var(--text-muted)] hover:text-[var(--status-error)]"
                >
                  <X className="h-2.5 w-2.5" aria-hidden="true" />
                </button>
              </span>
            );
          })}
        </div>
      )}

      {/* Search & Status filter chips */}
      <div className="space-y-2 border-b border-[var(--border-subtle)] p-2.5">
        <div className="relative">
          <Search
            className="pointer-events-none absolute left-2.5 top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-[var(--text-muted)]"
            aria-hidden="true"
          />
          <input
            type="search"
            value={lib.searchFilterText}
            onChange={(e) => setLibrarySearchFilter(e.target.value)}
            placeholder="Filter title, artist, album..."
            aria-label="Filter tracks"
            className="w-full rounded-md border border-[var(--border-subtle)] bg-[var(--bg-input)] py-1.5 pl-8 pr-7 text-xs text-[var(--text-primary)] placeholder:text-[var(--text-muted)] focus:border-[var(--border-focus)] focus:outline-none"
          />
          {lib.searchFilterText && (
            <button
              type="button"
              onClick={() => setLibrarySearchFilter('')}
              aria-label="Clear filter"
              className="absolute right-2 top-1/2 -translate-y-1/2 text-[var(--text-muted)] hover:text-[var(--text-primary)]"
            >
              <X className="h-3 w-3" aria-hidden="true" />
            </button>
          )}
        </div>

        <div className="flex flex-wrap gap-1" role="tablist" aria-label="Lyric status filter">
          {STATUS_TABS.map((tab) => {
            const active = lib.statusFilter === tab.id;
            return (
              <button
                key={tab.id}
                type="button"
                role="tab"
                aria-selected={active}
                onClick={() => setLibraryStatusFilter(tab.id)}
                className={`rounded px-2 py-0.5 text-[11px] font-medium transition ${
                  active
                    ? 'bg-[var(--accent-soft)] text-[var(--accent)]'
                    : 'bg-[var(--bg-elevated)] text-[var(--text-secondary)] hover:text-[var(--text-primary)]'
                }`}
              >
                {tab.label}
              </button>
            );
          })}
        </div>

        {showCheckboxes && (
          <div className="flex items-center justify-between rounded bg-[var(--bg-elevated)] px-2 py-1 text-[11px]">
            <span className="text-[var(--text-secondary)]">
              {lib.checkedTrackIds.size} selected
            </span>
            <div className="flex items-center gap-2">
              <button
                type="button"
                onClick={() => setTracksChecked(filteredTracks.map((t) => t.id), true)}
                className="text-[var(--accent)] hover:underline"
              >
                All shown
              </button>
              <button
                type="button"
                onClick={clearBatchChecks}
                className="text-[var(--text-muted)] hover:text-[var(--text-primary)]"
              >
                Clear
              </button>
              {lib.checkedTrackIds.size > 0 && (
                <button
                  type="button"
                  onClick={() => setActivityTab('batch')}
                  className="font-semibold text-[var(--accent)] hover:underline"
                >
                  Open Batch
                </button>
              )}
            </div>
          </div>
        )}
      </div>

      {/* Virtualized Track List */}
      <div
        ref={scrollContainerRef}
        role="listbox"
        aria-label="Tracks"
        className="flex-1 overflow-y-auto px-2 py-2"
      >
        {lib.tracks.length === 0 ? (
          <div className="flex h-full flex-col items-center justify-center px-4 text-center">
            <p className="text-xs font-medium text-[var(--text-secondary)]">
              {lib.loading ? 'Loading music library...' : 'No music folders scanned yet.'}
            </p>
            {!lib.loading && (
              <button
                type="button"
                onClick={() => void addFolderViaDialog()}
                className="mt-3 rounded-md bg-[var(--accent)] px-3 py-1.5 text-xs font-semibold text-[var(--text-inverse)] transition hover:bg-[var(--accent-hover)]"
              >
                Add Music Folder
              </button>
            )}
          </div>
        ) : filteredTracks.length === 0 ? (
          <div className="px-3 py-8 text-center text-xs text-[var(--text-muted)]">
            No tracks match the current filter.
          </div>
        ) : (
          <div
            style={{
              height: `${virtualizer.getTotalSize()}px`,
              width: '100%',
              position: 'relative',
            }}
          >
            {virtualItems.map((vItem) => {
              const track = filteredTracks[vItem.index]!;
              const hasRoleAlert =
                isMultiLayerDocument(track.activeLyrics) &&
                track.layerRoleStatus !== undefined &&
                track.layerRoleStatus !== 'ok';

              return (
                <div
                  key={track.id}
                  style={{
                    position: 'absolute',
                    top: 0,
                    left: 0,
                    width: '100%',
                    height: `${vItem.size}px`,
                    transform: `translateY(${vItem.start}px)`,
                  }}
                >
                  <TrackListItem
                    track={track}
                    selected={lib.selectedTrackId === track.id}
                    isPlayingTrack={isPlaying && activePlayerTrackId === track.id}
                    hasDraft={dirtyOrDraftIds.has(track.id)}
                    hasRoleAlert={hasRoleAlert}
                    showCheckbox={showCheckboxes}
                    checked={lib.checkedTrackIds.has(track.id)}
                    onSelect={handleSelectTrack}
                    onToggleCheck={toggleTrackBatchCheck}
                    onDoublePlay={handleDoublePlay}
                  />
                </div>
              );
            })}
          </div>
        )}
      </div>
    </aside>
  );
}
