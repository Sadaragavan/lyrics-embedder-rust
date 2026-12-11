import { editorStore, type TrackEditorSession } from '../stores/editorStore';
import { uiStore } from '../stores/uiStore';
import { getElectronApi } from './electronBridge';

const AUTOSAVE_DEBOUNCE_MS = 650;

class DraftAutosaverService {
  private timers = new Map<string, ReturnType<typeof setTimeout>>();

  scheduleTrackSave(trackId: string): void {
    const existing = this.timers.get(trackId);
    if (existing) {
      clearTimeout(existing);
    }
    const timer = setTimeout(() => {
      this.timers.delete(trackId);
      void this.flushTrack(trackId);
    }, AUTOSAVE_DEBOUNCE_MS);
    this.timers.set(trackId, timer);
  }

  cancelTrack(trackId: string): void {
    const existing = this.timers.get(trackId);
    if (existing) {
      clearTimeout(existing);
      this.timers.delete(trackId);
    }
  }

  async flushTrack(trackId: string): Promise<void> {
    const session: TrackEditorSession | undefined =
      editorStore.getState().sessionsByTrackId[trackId];
    if (!session) return;

    try {
      if (!session.dirty) {
        await getElectronApi().deleteDraft(trackId);
        return;
      }

      const entry = {
        trackId: session.trackId,
        filePath: session.filePath,
        rawText: session.rawText,
        keepWordTimestamps: uiStore.getState().settings.keepWordTimestamps,
        updatedAtMs: Date.now(),
      };
      await getElectronApi().saveDraft(entry, session.lineRoles);
      editorStore.setState((s) => ({
        ...s,
        draftsByTrackId: {
          ...s.draftsByTrackId,
          [trackId]: entry,
        },
      }));
    } catch {
      // Draft persistence failures stay non-fatal while user keeps editing in memory.
    }
  }
}

export const draftAutosaver = new DraftAutosaverService();
