import { useEffect, useMemo } from 'react';
import {
  attachLineRoles,
  extractLineRoles,
  normalizeLyrics,
  parseLyrics,
  serializeLyrics,
} from '../../../shared/lyrics';
import type {
  DraftEntry,
  LyricDocument,
  LyricLayerRole,
  SaveMode,
  TrackInfo,
} from '../../../shared/types';
import { getElectronApi } from '../services/electronBridge';
import { createStore, useStore } from './createStore';
import { upsertLibraryTrack } from './libraryStore';
import { addToast, setActiveDrawer, uiStore } from './uiStore';

export interface EditorSnapshot {
  rawText: string;
  lineRoles?: LyricLayerRole[][];
}

export interface TrackEditorSession {
  trackId: string;
  filePath: string;
  baselineRaw: string;
  rawText: string;
  document: LyricDocument;
  lineRoles: LyricLayerRole[][];
  past: EditorSnapshot[];
  future: EditorSnapshot[];
  dirty: boolean;
}

export interface AlignmentWorkbenchSession {
  trackId: string;
  targetRole: 'translation' | 'romanization';
  incomingRaw: string;
  incomingLabel: string;
  returnToDiscover: boolean;
}

export interface EditorState {
  sessionsByTrackId: Record<string, TrackEditorSession>;
  draftsByTrackId: Record<string, DraftEntry>;
  savingTrackId: string | null;
  workbench: AlignmentWorkbenchSession | null;
}

const MAX_UNDO_DEPTH = 60;

export const editorStore = createStore<EditorState>({
  sessionsByTrackId: {},
  draftsByTrackId: {},
  savingTrackId: null,
  workbench: null,
});

function buildSessionFromRaw(
  track: TrackInfo,
  rawText: string,
  baselineRaw: string,
  explicitRoles?: LyricLayerRole[][],
): TrackEditorSession {
  const baseDoc = parseLyrics(rawText);
  const resolvedRoles = explicitRoles ?? extractLineRoles(baseDoc);
  const doc = attachLineRoles(baseDoc, resolvedRoles);
  return {
    trackId: track.id,
    filePath: track.filePath,
    baselineRaw,
    rawText,
    document: doc,
    lineRoles: resolvedRoles,
    past: [],
    future: [],
    dirty: rawText !== baselineRaw,
  };
}

export function hydrateEditorDrafts(
  drafts: Record<string, DraftEntry>,
  tracks: readonly TrackInfo[],
  draftRoles?: Record<string, LyricLayerRole[][]>,
): void {
  const trackMap = new Map(tracks.map((t) => [t.id, t]));
  const sessions: Record<string, TrackEditorSession> = {};

  for (const [trackId, draft] of Object.entries(drafts)) {
    const track = trackMap.get(trackId);
    if (!track) continue;
    const baselineRaw = serializeLyrics(track.activeLyrics, { keepWordTimestamps: true });
    const roles = draftRoles?.[trackId] ?? track.savedLineRoles;
    sessions[trackId] = buildSessionFromRaw(track, draft.rawText, baselineRaw, roles);
  }

  editorStore.setState((s) => ({
    ...s,
    draftsByTrackId: { ...drafts },
    sessionsByTrackId: sessions,
  }));
}

/**
 * Pure read-only snapshot builder (safe during React render with zero store writes). Returns the
 * stored session itself while the track is unchanged; otherwise reconciles it: a clean session is
 * rebuilt, a dirty one keeps its edits and is compared against the new baseline.
 */
export function buildTrackSessionPreview(
  track: TrackInfo,
  state: EditorState = editorStore.getState(),
): TrackEditorSession {
  const baselineRaw = serializeLyrics(track.activeLyrics, { keepWordTimestamps: true });
  const existing = state.sessionsByTrackId[track.id];
  if (existing) {
    if (existing.baselineRaw === baselineRaw && existing.filePath === track.filePath) {
      return existing;
    }
    if (!existing.dirty) {
      return buildSessionFromRaw(track, baselineRaw, baselineRaw, track.savedLineRoles);
    }
    return {
      ...existing,
      baselineRaw,
      filePath: track.filePath,
      dirty: existing.rawText !== baselineRaw,
    };
  }
  const draft = state.draftsByTrackId[track.id];
  const initialRaw = draft ? draft.rawText : baselineRaw;
  return buildSessionFromRaw(track, initialRaw, baselineRaw, track.savedLineRoles);
}

/** Referentially stable React hook hydrating and reading a track's editor session. */
export function useTrackEditorSession(track: TrackInfo): TrackEditorSession {
  const storedSession = useStore(editorStore, (s) => s.sessionsByTrackId[track.id]);
  const storedDraft = useStore(editorStore, (s) => s.draftsByTrackId[track.id]);

  useEffect(() => {
    ensureTrackEditorSession(track);
  }, [track]);

  return useMemo(() => {
    const state = editorStore.getState();
    return buildTrackSessionPreview(track, {
      ...state,
      sessionsByTrackId: storedSession ? { [track.id]: storedSession } : {},
      draftsByTrackId: storedDraft ? { [track.id]: storedDraft } : state.draftsByTrackId,
    });
  }, [storedSession, storedDraft, track]);
}

export function ensureTrackEditorSession(track: TrackInfo): TrackEditorSession {
  const existing = editorStore.getState().sessionsByTrackId[track.id];
  const session = buildTrackSessionPreview(track);
  if (session !== existing) {
    editorStore.setState((s) => ({
      ...s,
      sessionsByTrackId: {
        ...s.sessionsByTrackId,
        [track.id]: session,
      },
    }));
  }
  return session;
}

export function updateTrackLyrics(
  track: TrackInfo,
  nextRaw: string,
  options?: {
    lineRoles?: LyricLayerRole[][];
    pushHistory?: boolean;
  },
): void {
  const current = ensureTrackEditorSession(track);
  const parsed = parseLyrics(nextRaw);
  const nextRoles = options?.lineRoles ?? extractLineRoles(parsed);
  const doc = attachLineRoles(parsed, nextRoles);
  const pushHistory = options?.pushHistory !== false;

  const past = pushHistory
    ? [...current.past.slice(-(MAX_UNDO_DEPTH - 1)), { rawText: current.rawText, lineRoles: current.lineRoles }]
    : current.past;

  const nextSession: TrackEditorSession = {
    ...current,
    rawText: nextRaw,
    document: doc,
    lineRoles: nextRoles,
    past,
    future: pushHistory ? [] : current.future,
    dirty: nextRaw !== current.baselineRaw,
  };

  editorStore.setState((s) => ({
    ...s,
    sessionsByTrackId: {
      ...s.sessionsByTrackId,
      [track.id]: nextSession,
    },
  }));
}

export function undoTrackEdit(trackId: string): boolean {
  const cur = editorStore.getState().sessionsByTrackId[trackId];
  if (!cur || cur.past.length === 0) return false;
  const prevSnap = cur.past[cur.past.length - 1]!;
  const parsed = parseLyrics(prevSnap.rawText);
  const roles = prevSnap.lineRoles ?? extractLineRoles(parsed);
  const nextSession: TrackEditorSession = {
    ...cur,
    rawText: prevSnap.rawText,
    document: attachLineRoles(parsed, roles),
    lineRoles: roles,
    past: cur.past.slice(0, -1),
    future: [{ rawText: cur.rawText, lineRoles: cur.lineRoles }, ...cur.future.slice(0, MAX_UNDO_DEPTH - 1)],
    dirty: prevSnap.rawText !== cur.baselineRaw,
  };
  editorStore.setState((s) => ({
    ...s,
    sessionsByTrackId: { ...s.sessionsByTrackId, [trackId]: nextSession },
  }));
  return true;
}

export function redoTrackEdit(trackId: string): boolean {
  const cur = editorStore.getState().sessionsByTrackId[trackId];
  if (!cur || cur.future.length === 0) return false;
  const nextSnap = cur.future[0]!;
  const parsed = parseLyrics(nextSnap.rawText);
  const roles = nextSnap.lineRoles ?? extractLineRoles(parsed);
  const nextSession: TrackEditorSession = {
    ...cur,
    rawText: nextSnap.rawText,
    document: attachLineRoles(parsed, roles),
    lineRoles: roles,
    past: [...cur.past.slice(-(MAX_UNDO_DEPTH - 1)), { rawText: cur.rawText, lineRoles: cur.lineRoles }],
    future: cur.future.slice(1),
    dirty: nextSnap.rawText !== cur.baselineRaw,
  };
  editorStore.setState((s) => ({
    ...s,
    sessionsByTrackId: { ...s.sessionsByTrackId, [trackId]: nextSession },
  }));
  return true;
}

export function normalizeTrackSession(track: TrackInfo): void {
  const cur = ensureTrackEditorSession(track);
  const keepWord = uiStore.getState().settings.keepWordTimestamps;
  const normDoc = normalizeLyrics(cur.document, { keepWordTimestamps: keepWord });
  const normalizedRaw = serializeLyrics(normDoc, { keepWordTimestamps: keepWord });
  updateTrackLyrics(track, normalizedRaw, {
    lineRoles: extractLineRoles(normDoc),
    pushHistory: true,
  });
}

export async function revertTrackDraft(track: TrackInfo): Promise<void> {
  const baselineRaw = serializeLyrics(track.activeLyrics, { keepWordTimestamps: true });
  const baseSession = buildSessionFromRaw(track, baselineRaw, baselineRaw, track.savedLineRoles);
  editorStore.setState((s) => {
    const nextDrafts = { ...s.draftsByTrackId };
    delete nextDrafts[track.id];
    return {
      ...s,
      draftsByTrackId: nextDrafts,
      sessionsByTrackId: { ...s.sessionsByTrackId, [track.id]: baseSession },
    };
  });
  await getElectronApi().deleteDraft(track.id);
}

/** Forgets the editor session and draft of a track whose file was just rewritten elsewhere. */
export function discardTrackEdits(trackId: string): void {
  editorStore.setState((s) => {
    const sessionsByTrackId = { ...s.sessionsByTrackId };
    const draftsByTrackId = { ...s.draftsByTrackId };
    delete sessionsByTrackId[trackId];
    delete draftsByTrackId[trackId];
    return { ...s, sessionsByTrackId, draftsByTrackId };
  });
}

export async function saveTrackLyricsSession(
  track: TrackInfo,
  mode?: SaveMode,
): Promise<boolean> {
  const session = ensureTrackEditorSession(track);
  editorStore.setState((s) => ({ ...s, savingTrackId: track.id }));
  try {
    const settings = uiStore.getState().settings;
    const outcome = await getElectronApi().saveTrackLyrics({
      filePath: track.filePath,
      rawLyrics: session.rawText,
      mode: mode ?? settings.saveMode,
      removeExtraLyricTags: settings.removeExtraLyricTags,
      createBackup: settings.createBackupOnWrite,
      lineRoles: session.lineRoles,
    });

    if (!outcome.result.ok) {
      addToast('error', 'Save failed', outcome.result.errorMessage ?? 'Unable to save lyrics.');
      return false;
    }

    if (outcome.updatedTrack) {
      upsertLibraryTrack(outcome.updatedTrack);
    }

    const refreshedTrack = outcome.updatedTrack ?? track;
    const verifiedRaw = serializeLyrics(refreshedTrack.activeLyrics, { keepWordTimestamps: true });
    const cleanSession = buildSessionFromRaw(
      refreshedTrack,
      verifiedRaw,
      verifiedRaw,
      refreshedTrack.savedLineRoles,
    );

    editorStore.setState((s) => {
      const nextDrafts = { ...s.draftsByTrackId };
      delete nextDrafts[track.id];
      return {
        ...s,
        draftsByTrackId: nextDrafts,
        sessionsByTrackId: { ...s.sessionsByTrackId, [track.id]: cleanSession },
      };
    });

    if (outcome.result.warningMessage) {
      addToast('warning', 'Saved with warning', outcome.result.warningMessage);
    } else {
      addToast('success', 'Lyrics saved', track.fileName);
    }
    return true;
  } catch (err) {
    addToast('error', 'Save error', err instanceof Error ? err.message : String(err));
    return false;
  } finally {
    editorStore.setState((s) => ({
      ...s,
      savingTrackId: s.savingTrackId === track.id ? null : s.savingTrackId,
    }));
  }
}

export function openAlignmentWorkbench(session: AlignmentWorkbenchSession): void {
  editorStore.setState((s) => ({ ...s, workbench: session }));
  setActiveDrawer('workbench');
}

export function closeAlignmentWorkbench(): void {
  editorStore.setState((s) => ({ ...s, workbench: null }));
  setActiveDrawer('none');
}
