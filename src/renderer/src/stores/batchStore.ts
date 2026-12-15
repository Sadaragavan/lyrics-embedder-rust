import type {
  BatchFetchItemResult,
  BatchProgressUpdate,
  BatchSaveItemResult,
  BatchSaveTrackInput,
} from '../../../shared/types';
import { draftAutosaver } from '../services/draftAutosaver';
import { getElectronApi } from '../services/electronBridge';
import { createStore } from './createStore';
import { discardTrackEdits } from './editorStore';
import { libraryStore, upsertLibraryTrack } from './libraryStore';
import { switchOffUnreachable } from './searchStore';
import { addToast } from './uiStore';

export type BatchScope = 'checked' | 'missing' | 'all';

export interface BatchState {
  running: boolean;
  /** What the progress strip is counting. */
  phase?: 'fetch' | 'save';
  /** Kept so that leaving the screen does not hide the results of a run. */
  scope?: BatchScope;
  progress: BatchProgressUpdate | null;
  fetchResults: BatchFetchItemResult[];
  saveResults: BatchSaveItemResult[];
}

export const batchStore = createStore<BatchState>({
  running: false,
  progress: null,
  fetchResults: [],
  saveResults: [],
});

let progressUnsub: (() => void) | null = null;

function ensureBatchProgressSub(): void {
  if (progressUnsub) return;
  progressUnsub = getElectronApi().onBatchProgress((update) => {
    batchStore.setState((s) => ({ ...s, progress: update }));
  });
}

export function setBatchScope(scope: BatchScope): void {
  batchStore.setState((s) => (s.scope === scope ? s : { ...s, scope }));
}

function startingProgress(total: number): BatchProgressUpdate {
  return {
    total,
    completed: 0,
    succeeded: 0,
    failed: 0,
    currentTrackId: null,
    currentFileName: null,
  };
}

/** Mirrors the links the backend saved, so other screens show them straight away. */
function linkSureVideos(results: readonly BatchFetchItemResult[]): void {
  for (const { trackId, youtubeMatch } of results) {
    const track = libraryStore.getState().tracks.find((t) => t.id === trackId);
    if (!youtubeMatch?.sure || !track || track.youtubeVideoId) continue;
    upsertLibraryTrack({
      ...track,
      youtubeVideoId: youtubeMatch.videoId,
      youtubeMatchConfidence: 'sure',
      youtubeMatchConfirmed: 'auto',
    });
  }
}

export async function runBatchFetch(trackIds: readonly string[]): Promise<BatchFetchItemResult[]> {
  ensureBatchProgressSub();
  batchStore.setState((s) => ({
    ...s,
    running: true,
    phase: 'fetch',
    progress: startingProgress(trackIds.length),
    fetchResults: [],
    saveResults: [],
  }));

  try {
    const results = await getElectronApi().batchFetchLyrics([...trackIds]);
    batchStore.setState((s) => ({ ...s, running: false, fetchResults: results }));
    linkSureVideos(results);
    const okCount = results.filter((r) => r.status === 'matched').length;
    addToast('info', 'Batch fetch finished', `Matched ${okCount} of ${results.length} tracks.`);
    await switchOffUnreachable(results.flatMap((r) => r.regionBlocked ?? []));
    return results;
  } catch (err) {
    batchStore.setState((s) => ({ ...s, running: false }));
    addToast('error', 'Batch fetch failed', err instanceof Error ? err.message : String(err));
    return [];
  }
}

export async function cancelBatchFetch(): Promise<void> {
  await getElectronApi().batchCancelFetch();
}

export async function runBatchSave(
  items: readonly BatchSaveTrackInput[],
): Promise<BatchSaveItemResult[]> {
  ensureBatchProgressSub();
  // A pending autosave must not write a draft back over the file being saved.
  for (const item of items) draftAutosaver.cancelTrack(item.trackId);
  batchStore.setState((s) => ({
    ...s,
    running: true,
    phase: 'save',
    progress: startingProgress(items.length),
  }));
  try {
    const results = await getElectronApi().batchSaveLyrics([...items]);
    for (const item of results) {
      if (item.updatedTrack) {
        upsertLibraryTrack(item.updatedTrack);
      }
      if (item.result.ok) {
        discardTrackEdits(item.trackId);
      } else {
        draftAutosaver.scheduleTrackSave(item.trackId);
      }
    }
    const saved = new Set(results.map((r) => r.trackId));
    batchStore.setState((s) => ({
      ...s,
      running: false,
      // Earlier saves stay listed, so they are not offered for writing again.
      saveResults: [...s.saveResults.filter((r) => !saved.has(r.trackId)), ...results],
    }));
    const okCount = results.filter((r) => r.result.ok).length;
    addToast(
      okCount === results.length ? 'success' : 'warning',
      'Batch save finished',
      `Saved ${okCount} of ${results.length} tracks.`,
    );
    return results;
  } catch (err) {
    batchStore.setState((s) => ({ ...s, running: false }));
    addToast('error', 'Batch save failed', err instanceof Error ? err.message : String(err));
    return [];
  }
}
