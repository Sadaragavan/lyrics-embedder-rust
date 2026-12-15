import { useEffect, useMemo, useState } from 'react';
import {
  CheckSquare,
  Download,
  Play,
  RefreshCw,
  Save,
  Square,
  X,
} from 'lucide-react';
import type { BatchRunOptions, BatchSaveTrackInput } from '../../../../shared/types';
import { ConfirmDialog } from '../dialogs/ConfirmDialog';
import { BatchProgressPanel } from './BatchProgressPanel';
import { BatchRunDialog } from './BatchRunDialog';
import {
  batchStore,
  cancelBatchFetch,
  runBatchFetch,
  runBatchSave,
  setBatchScope,
  type BatchScope,
} from '../../stores/batchStore';
import { useStore } from '../../stores/createStore';
import { editorStore } from '../../stores/editorStore';
import {
  clearBatchChecks,
  libraryStore,
  setTracksChecked,
  toggleTrackBatchCheck,
} from '../../stores/libraryStore';
import { uiStore } from '../../stores/uiStore';

/** Batch fetch and embedding workspace with progress bar, review flags, and WAV sidecar handling. */
export function BatchWorkspace() {
  const lib = useStore(libraryStore);
  const batch = useStore(batchStore);
  const saveMode = useStore(uiStore, (s) => s.settings.saveMode);

  const [scope, setScope] = useState<BatchScope>(
    () => batch.scope ?? (lib.checkedTrackIds.size > 0 ? 'checked' : 'missing'),
  );
  useEffect(() => setBatchScope(scope), [scope]);
  const editor = useStore(editorStore);
  const [includeNeedsReview, setIncludeNeedsReview] = useState(false);
  const [confirmSaveOpen, setConfirmSaveOpen] = useState(false);
  const [runDialogOpen, setRunDialogOpen] = useState(false);

  const targetTracks = useMemo(() => {
    if (scope === 'checked') {
      return lib.tracks.filter((t) => lib.checkedTrackIds.has(t.id));
    }
    if (scope === 'missing') {
      return lib.tracks.filter((t) => t.status.lyricType === 'empty');
    }
    return lib.tracks;
  }, [lib.tracks, lib.checkedTrackIds, scope]);

  const missingCount = useMemo(
    () => lib.tracks.filter((t) => t.status.lyricType === 'empty').length,
    [lib.tracks],
  );

  const resultByTrackId = useMemo(
    () => new Map(batch.fetchResults.map((r) => [r.trackId, r])),
    [batch.fetchResults],
  );

  const saveByTrackId = useMemo(
    () => new Map(batch.saveResults.map((r) => [r.trackId, r])),
    [batch.saveResults],
  );

  const trackById = useMemo(
    () => new Map(lib.tracks.map((t) => [t.id, t])),
    [lib.tracks],
  );

  // A saved track stops being "missing", but stays listed so its outcome can be read.
  const rows = useMemo(() => {
    const inScope = new Set(targetTracks.map((t) => t.id));
    return lib.tracks.filter((t) => inScope.has(t.id) || saveByTrackId.has(t.id));
  }, [lib.tracks, targetTracks, saveByTrackId]);
  const listedIds = useMemo(() => new Set(rows.map((t) => t.id)), [rows]);

  // Only what is listed, and not already written, is offered for saving.
  const savableItems: BatchSaveTrackInput[] = useMemo(() => {
    const items: BatchSaveTrackInput[] = [];
    for (const res of batch.fetchResults) {
      const eligible =
        res.status === 'matched' || (includeNeedsReview && res.status === 'needs_review');
      if (!eligible || !res.rawLyrics || saveByTrackId.get(res.trackId)?.result.ok) continue;
      const track = trackById.get(res.trackId);
      if (!track || !listedIds.has(track.id)) continue;
      items.push({
        trackId: track.id,
        filePath: track.filePath,
        rawLyrics: res.rawLyrics,
        mode: track.format === 'wav' ? 'sidecar' : saveMode,
        lineRoles: res.lineRoles,
      });
    }
    return items;
  }, [batch.fetchResults, includeNeedsReview, saveMode, trackById, saveByTrackId, listedIds]);

  const unsavedEditCount = savableItems.filter(
    (i) => editor.sessionsByTrackId[i.trackId]?.dirty || editor.draftsByTrackId[i.trackId],
  ).length;

  const embeddedCount = savableItems.filter((i) => i.mode !== 'sidecar').length;
  const sidecarCount = savableItems.filter((i) => i.mode !== 'embedded').length;

  const pct =
    batch.progress && batch.progress.total > 0
      ? Math.min(100, Math.round((batch.progress.completed / batch.progress.total) * 100))
      : 0;

  return (
    <section
      aria-label="Batch Workspace"
      data-testid="workspace-batch"
      className="flex h-full flex-col overflow-hidden bg-[var(--bg-app)]"
    >
      {/* Header & Controls */}
      <div className="space-y-3 border-b border-[var(--border-subtle)] bg-[var(--bg-surface)] px-5 py-3.5">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div>
            <h1 className="text-sm font-semibold text-[var(--text-primary)]">
              Batch Fetch &amp; Embed
            </h1>
            <p className="text-xs text-[var(--text-secondary)]">
              Respects provider priority, holds line-synced results while a word-capable source is
              pending, and skips removed fingerprints. With Limusic on, unlinked tracks are matched
              on YouTube Music first.
            </p>
          </div>

          <div className="flex flex-wrap items-center gap-2">
            {batch.running ? (
              <button
                type="button"
                onClick={() => void cancelBatchFetch()}
                data-testid="batch-cancel-btn"
                className="inline-flex items-center gap-1.5 rounded-md bg-[var(--status-error-soft)] px-3 py-1.5 text-xs font-semibold text-[var(--status-error)] hover:opacity-90"
              >
                <X className="h-3.5 w-3.5" aria-hidden="true" />
                <span>Cancel</span>
              </button>
            ) : (
              <button
                type="button"
                disabled={targetTracks.length === 0}
                onClick={() => setRunDialogOpen(true)}
                data-testid="batch-fetch-btn"
                className="inline-flex items-center gap-1.5 rounded-md bg-[var(--accent)] px-3.5 py-1.5 text-xs font-semibold text-[var(--text-inverse)] hover:bg-[var(--accent-hover)] disabled:opacity-45"
              >
                <Download className="h-3.5 w-3.5" aria-hidden="true" />
                <span>Fetch Lyrics ({targetTracks.length})</span>
              </button>
            )}

            <button
              type="button"
              disabled={batch.running || savableItems.length === 0}
              onClick={() => setConfirmSaveOpen(true)}
              data-testid="batch-save-btn"
              className="inline-flex items-center gap-1.5 rounded-md border border-[var(--border-strong)] bg-[var(--bg-elevated)] px-3 py-1.5 text-xs font-semibold text-[var(--text-primary)] hover:bg-[var(--bg-hover)] disabled:opacity-45"
            >
              <Save className="h-3.5 w-3.5 text-[var(--accent)]" aria-hidden="true" />
              <span>Save Matched ({savableItems.length})</span>
            </button>
          </div>
        </div>

        {/* Scope & Quick Selection Bar */}
        <div className="flex flex-wrap items-center justify-between gap-2 text-xs">
          <div className="flex items-center gap-1 rounded-lg bg-[var(--bg-elevated)] p-0.5">
            {(
              [
                ['checked', `Checked (${lib.checkedTrackIds.size})`],
                ['missing', `Missing (${missingCount})`],
                ['all', `All Tracks (${lib.tracks.length})`],
              ] as const
            ).map(([key, label]) => (
              <button
                key={key}
                type="button"
                onClick={() => setScope(key)}
                aria-pressed={scope === key}
                className={`rounded-md px-2.5 py-1 text-xs font-medium transition ${
                  scope === key
                    ? 'bg-[var(--accent-soft)] text-[var(--accent)]'
                    : 'text-[var(--text-secondary)] hover:text-[var(--text-primary)]'
                }`}
              >
                {label}
              </button>
            ))}
          </div>

          <div className="flex flex-wrap items-center gap-3 text-[11px] text-[var(--text-secondary)]">
            <label className="inline-flex items-center gap-1.5 cursor-pointer">
              <input
                type="checkbox"
                checked={includeNeedsReview}
                onChange={(e) => setIncludeNeedsReview(e.target.checked)}
                className="accent-[var(--accent)]"
              />
              <span>Include needs-review items when saving</span>
            </label>

            {scope === 'checked' && (
              <div className="flex items-center gap-1.5">
                <button
                  type="button"
                  onClick={() => setTracksChecked(lib.tracks.map((t) => t.id), true)}
                  className="hover:text-[var(--accent)]"
                >
                  Check All
                </button>
                <span>·</span>
                <button
                  type="button"
                  onClick={clearBatchChecks}
                  className="hover:text-[var(--accent)]"
                >
                  Clear
                </button>
              </div>
            )}
          </div>
        </div>

        {/* Progress Strip */}
        {(batch.running || batch.progress) && batch.progress && (
          <div
            data-testid="batch-progress-bar"
            className="space-y-1 rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-input)] px-3 py-2 text-xs"
          >
            <div className="flex items-center justify-between">
              <span className="flex items-center gap-1.5 text-[var(--text-primary)]">
                {batch.running ? (
                  <RefreshCw className="h-3.5 w-3.5 animate-spin text-[var(--accent)]" aria-hidden="true" />
                ) : (
                  <Play className="h-3.5 w-3.5 text-[var(--accent)]" aria-hidden="true" />
                )}
                <span>
                  {batch.running
                    ? `${batch.phase === 'save' ? 'Saving' : 'Searching'} ${batch.progress.currentFileName ?? '...'}`
                    : batch.phase === 'save'
                      ? 'Save complete'
                      : 'Search complete'}
                </span>
              </span>
              <span className="font-mono text-[11px] text-[var(--text-secondary)]">
                {batch.progress.completed}/{batch.progress.total} ({pct}%) ·{' '}
                {batch.phase === 'save' ? 'Saved' : 'Matched'} {batch.progress.succeeded} ·{' '}
                {batch.phase === 'save' ? 'Failed' : 'Unmatched/Err'} {batch.progress.failed}
              </span>
            </div>
            <div className="h-1.5 w-full overflow-hidden rounded-full bg-[var(--bg-elevated)]">
              <div
                className="h-full bg-[var(--accent)] transition-all"
                style={{ width: `${pct}%` }}
              />
            </div>
          </div>
        )}

        {batch.runTrackIds && batch.runTrackIds.length > 0 && (
          <BatchProgressPanel
            trackIds={batch.runTrackIds}
            tracks={trackById}
            progress={batch.trackProgress ?? {}}
          />
        )}
      </div>

      {/* Track Queue & Results Table */}
      <div className="flex-1 overflow-y-auto p-4">
        {rows.length === 0 ? (
          <div className="flex h-48 flex-col items-center justify-center rounded-xl border border-dashed border-[var(--border-subtle)] text-center text-xs text-[var(--text-muted)]">
            {scope === 'checked'
              ? 'No checked tracks. Toggle Multi-Select in the sidebar or switch scope to Missing.'
              : 'No tracks match this batch filter.'}
          </div>
        ) : (
          <div className="space-y-1.5">
            {rows.map((track) => {
              const res = resultByTrackId.get(track.id);
              const saved = saveByTrackId.get(track.id);
              const isChecked = lib.checkedTrackIds.has(track.id);

              return (
                <div
                  key={track.id}
                  data-testid={`batch-row-${track.id}`}
                  className="flex flex-wrap items-center justify-between gap-3 rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-surface)] px-3.5 py-2 text-xs"
                >
                  <div className="flex min-w-0 flex-1 items-center gap-2.5">
                    <button
                      type="button"
                      onClick={() => toggleTrackBatchCheck(track.id)}
                      aria-label={`Toggle batch selection for ${track.metadata.title || track.fileName}`}
                      className="text-[var(--text-muted)] hover:text-[var(--accent)]"
                    >
                      {isChecked ? (
                        <CheckSquare className="h-4 w-4 text-[var(--accent)]" aria-hidden="true" />
                      ) : (
                        <Square className="h-4 w-4" aria-hidden="true" />
                      )}
                    </button>
                    <div className="min-w-0">
                      <div className="truncate font-medium text-[var(--text-primary)]">
                        {track.metadata.title || track.fileName}
                      </div>
                      <div className="truncate text-[11px] text-[var(--text-secondary)]">
                        {track.metadata.artist || 'Unknown Artist'} ·{' '}
                        <span className="font-mono uppercase">{track.format}</span>
                      </div>
                    </div>
                  </div>

                  <div className="flex flex-wrap items-center gap-1.5 text-[11px]">
                    {res ? (
                      <>
                        <span
                          className={`rounded px-2 py-0.5 font-mono uppercase ${
                            res.status === 'matched'
                              ? 'bg-[var(--status-ok-soft)] text-[var(--status-ok)]'
                              : res.status === 'needs_review'
                                ? 'bg-[var(--status-warn-soft)] text-[var(--status-warn)]'
                                : res.status === 'error' || res.status === 'canceled'
                                  ? 'bg-[var(--status-error-soft)] text-[var(--status-error)]'
                                  : 'bg-[var(--bg-elevated)] text-[var(--text-muted)]'
                          }`}
                        >
                          {res.status}
                        </span>
                        {res.provider && (
                          <span className="rounded bg-[var(--accent-soft)] px-2 py-0.5 text-[var(--accent)]">
                            {res.provider} ({res.lyricType})
                          </span>
                        )}
                        {res.youtubeMatch && (
                          <span
                            title={`${res.youtubeMatch.title} · ${res.youtubeMatch.artist} (${res.youtubeMatch.videoId}). ${
                              res.youtubeMatch.sure
                                ? 'Linked to this track. Change it in Discover if it is wrong.'
                                : 'Not saved to the track. Choose the right video in Discover.'
                            }`}
                            className={`max-w-64 truncate rounded px-2 py-0.5 ${
                              res.youtubeMatch.sure
                                ? 'bg-[var(--bg-elevated)] text-[var(--text-secondary)]'
                                : 'bg-[var(--status-warn-soft)] text-[var(--status-warn)]'
                            }`}
                          >
                            {res.youtubeMatch.sure ? 'Video linked' : 'Unsure video'}:{' '}
                            {res.youtubeMatch.title}
                          </span>
                        )}
                        {res.reviewReasons?.map((r) => (
                          <span
                            key={r}
                            className="rounded bg-[var(--status-warn-soft)] px-1.5 py-0.5 text-[10px] text-[var(--status-warn)]"
                          >
                            {r}
                          </span>
                        ))}
                        {res.errorMessage && (
                          <span className="text-[var(--status-error)]">{res.errorMessage}</span>
                        )}
                      </>
                    ) : (
                      <span className="rounded bg-[var(--bg-elevated)] px-2 py-0.5 text-[var(--text-muted)]">
                        {track.status.lyricType}
                      </span>
                    )}

                    {saved && (
                      <span
                        className={`rounded px-2 py-0.5 font-medium ${
                          saved.result.ok
                            ? 'bg-[var(--status-ok-soft)] text-[var(--status-ok)]'
                            : 'bg-[var(--status-error-soft)] text-[var(--status-error)]'
                        }`}
                      >
                        {saved.result.ok
                          ? saved.result.wroteSidecar && !saved.result.wroteEmbedded
                            ? 'Saved .lrc'
                            : 'Saved'
                          : saved.result.errorMessage ?? 'Save error'}
                      </span>
                    )}
                  </div>
                </div>
              );
            })}
          </div>
        )}
      </div>

      <BatchRunDialog
        open={runDialogOpen}
        trackCount={targetTracks.length}
        onCancel={() => setRunDialogOpen(false)}
        onStart={(options: BatchRunOptions) => {
          setRunDialogOpen(false);
          void runBatchFetch(
            targetTracks.map((t) => t.id),
            options,
          );
        }}
      />

      <ConfirmDialog
        open={confirmSaveOpen}
        danger
        title={`Overwrite ${savableItems.length} file(s)?`}
        message={`${embeddedCount} item(s) will write embedded tags and ${sidecarCount} will write .lrc sidecars. Existing lyrics in those places are replaced.${
          unsavedEditCount > 0
            ? ` Unsaved edits on ${unsavedEditCount} of these tracks will be discarded.`
            : ''
        }`}
        confirmLabel="Overwrite files"
        onCancel={() => setConfirmSaveOpen(false)}
        onConfirm={() => {
          setConfirmSaveOpen(false);
          void runBatchSave(savableItems);
        }}
      />
    </section>
  );
}
