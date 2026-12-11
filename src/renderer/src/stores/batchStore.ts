import type {
  BatchFetchItemResult,
  BatchProgressUpdate,
  BatchSaveItemResult,
  BatchSaveTrackInput,
} from '../../../shared/types';
import { getElectronApi } from '../services/electronBridge';
import { createStore } from './createStore';
import { upsertLibraryTrack } from './libraryStore';
import { addToast } from './uiStore';

export interface BatchState {
  running: boolean;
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

export async function runBatchFetch(trackIds: readonly string[]): Promise<BatchFetchItemResult[]> {
  ensureBatchProgressSub();
  batchStore.setState((s) => ({
    ...s,
    running: true,
    progress: {
      total: trackIds.length,
      completed: 0,
      succeeded: 0,
      failed: 0,
      currentTrackId: null,
      currentFileName: null,
    },
    fetchResults: [],
  }));

  try {
    const results = await getElectronApi().batchFetchLyrics([...trackIds]);
    batchStore.setState((s) => ({ ...s, running: false, fetchResults: results }));
    const okCount = results.filter((r) => r.status === 'matched').length;
    addToast('info', 'Batch fetch finished', `Matched ${okCount} of ${results.length} tracks.`);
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

export async function runBatchSave(items: readonly BatchSaveTrackInput[]): Promise<BatchSaveItemResult[]> {
  ensureBatchProgressSub();
  batchStore.setState((s) => ({ ...s, running: true, saveResults: [] }));
  try {
    const results = await getElectronApi().batchSaveLyrics([...items]);
    for (const item of results) {
      if (item.updatedTrack) {
        upsertLibraryTrack(item.updatedTrack);
      }
    }
    batchStore.setState((s) => ({ ...s, running: false, saveResults: results }));
    const okCount = results.filter((r) => r.result.ok).length;
    addToast('success', 'Batch save complete', `Saved ${okCount} of ${results.length} tracks.`);
    return results;
  } catch (err) {
    batchStore.setState((s) => ({ ...s, running: false }));
    addToast('error', 'Batch save failed', err instanceof Error ? err.message : String(err));
    return [];
  }
}
