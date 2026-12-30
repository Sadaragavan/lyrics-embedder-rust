import { editorStore, type TrackEditorSession } from '../stores/editorStore';
import { addToast, uiStore } from '../stores/uiStore';
import { getElectronApi } from './electronBridge';

const AUTOSAVE_DEBOUNCE_MS = 650;

class DraftAutosaverService {
  private timers = new Map<string, ReturnType<typeof setTimeout>>();
  private pending = new Map<string, Promise<void>>();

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

  flushTrack(trackId: string): Promise<void> {
    this.cancelTrack(trackId);
    const previous = this.pending.get(trackId) ?? Promise.resolve();
    const next = previous.then(() => this.persistTrack(trackId)).finally(() => {
      if (this.pending.get(trackId) === next) this.pending.delete(trackId);
    });
    this.pending.set(trackId, next);
    return next;
  }

  private async persistTrack(trackId: string): Promise<void> {
    const state = editorStore.getState();
    const session: TrackEditorSession | undefined =
      state.sessionsByTrackId[trackId];
    if (!session) return;

    try {
      if (!session.dirty && state.savingTrackId !== trackId) {
        await getElectronApi().deleteDraft(trackId);
        editorStore.setState((s) => {
          const drafts = { ...s.draftsByTrackId };
          delete drafts[trackId];
          return { ...s, draftsByTrackId: drafts };
        });
        return;
      }

      const entry = {
        trackId: session.trackId,
        filePath: session.filePath,
        rawText: session.rawText,
        keepWordTimestamps: uiStore.getState().settings.keepWordTimestamps,
        updatedAtMs: Date.now(),
      };
      await getElectronApi().saveDraft(entry, session.sourceLineRoles);
      editorStore.setState((s) => ({
        ...s,
        draftsByTrackId: {
          ...s.draftsByTrackId,
          [trackId]: entry,
        },
      }));
    } catch {
      addToast('warning', 'Draft could not be updated', 'Your edits are still open in the editor.');
    }
  }
}

export const draftAutosaver = new DraftAutosaverService();
