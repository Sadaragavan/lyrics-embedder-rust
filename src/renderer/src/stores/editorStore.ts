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
import { draftAutosaver } from '../services/draftAutosaver';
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
  baselineRoles: LyricLayerRole[][];
  rawText: string;
  document: LyricDocument;
  lineRoles: LyricLayerRole[][];
  sourceLineRoles: LyricLayerRole[][];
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

function sameRoles(a: LyricLayerRole[][], b: LyricLayerRole[][]): boolean {
  return a.length === b.length && a.every((row, i) =>
    row.length === b[i]?.length && row.every((role, j) => role === b[i]?.[j]),
  );
}

function isDirty(session: Pick<TrackEditorSession, 'rawText' | 'lineRoles' | 'baselineRaw' | 'baselineRoles'>): boolean {
  return session.rawText !== session.baselineRaw || !sameRoles(session.lineRoles, session.baselineRoles);
}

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
  const doc = explicitRoles ? attachLineRoles(baseDoc, explicitRoles) : baseDoc;
  const lineRoles = extractLineRoles(doc);
  const baselineRoles = extractLineRoles(normalizeLyrics(track.activeLyrics));
  return {
    trackId: track.id,
    filePath: track.filePath,
    baselineRaw,
    baselineRoles,
    rawText,
    document: doc,
    lineRoles,
    sourceLineRoles: explicitRoles ?? lineRoles,
    past: [],
    future: [],
    dirty: isDirty({ rawText, lineRoles, baselineRaw, baselineRoles }),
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
    const roles = draftRoles?.[trackId] ?? (baselineRaw === draft.rawText ? extractLineRoles(track.activeLyrics) : undefined);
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
  const baselineRoles = extractLineRoles(normalizeLyrics(track.activeLyrics));
  const existing = state.sessionsByTrackId[track.id];
  if (existing) {
    if (existing.baselineRaw === baselineRaw && existing.filePath === track.filePath
      && sameRoles(existing.baselineRoles, baselineRoles)) {
      return existing;
    }
    if (!existing.dirty) {
      return buildSessionFromRaw(track, baselineRaw, baselineRaw, baselineRoles);
    }
    return {
      ...existing,
      baselineRaw,
      baselineRoles,
      filePath: track.filePath,
      dirty: isDirty({ ...existing, baselineRaw, baselineRoles }),
    };
  }
  const draft = state.draftsByTrackId[track.id];
  const initialRaw = draft ? draft.rawText : baselineRaw;
  return buildSessionFromRaw(track, initialRaw, baselineRaw, initialRaw === baselineRaw ? baselineRoles : undefined);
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
  const sourceLineRoles = options?.lineRoles ?? extractLineRoles(parsed);
  const doc = options?.lineRoles ? attachLineRoles(parsed, sourceLineRoles) : parsed;
  const nextRoles = extractLineRoles(doc);
  const pushHistory = options?.pushHistory !== false;

  const past = pushHistory
    ? [...current.past.slice(-(MAX_UNDO_DEPTH - 1)), { rawText: current.rawText, lineRoles: current.sourceLineRoles }]
    : current.past;

  const nextSession: TrackEditorSession = {
    ...current,
    rawText: nextRaw,
    document: doc,
    lineRoles: nextRoles,
    sourceLineRoles,
    past,
    future: pushHistory ? [] : current.future,
    dirty: isDirty({ ...current, rawText: nextRaw, lineRoles: nextRoles }),
  };

  editorStore.setState((s) => ({
    ...s,
    sessionsByTrackId: {
      ...s.sessionsByTrackId,
      [track.id]: nextSession,
    },
  }));
  draftAutosaver.scheduleTrackSave(track.id);
}

export function undoTrackEdit(trackId: string): boolean {
  const cur = editorStore.getState().sessionsByTrackId[trackId];
  if (!cur || cur.past.length === 0) return false;
  const prevSnap = cur.past[cur.past.length - 1]!;
  const parsed = parseLyrics(prevSnap.rawText);
  const document = prevSnap.lineRoles ? attachLineRoles(parsed, prevSnap.lineRoles) : parsed;
  const roles = extractLineRoles(document);
  const nextSession: TrackEditorSession = {
    ...cur,
    rawText: prevSnap.rawText,
    document,
    lineRoles: roles,
    sourceLineRoles: prevSnap.lineRoles ?? roles,
    past: cur.past.slice(0, -1),
    future: [{ rawText: cur.rawText, lineRoles: cur.sourceLineRoles }, ...cur.future.slice(0, MAX_UNDO_DEPTH - 1)],
    dirty: isDirty({ ...cur, rawText: prevSnap.rawText, lineRoles: roles }),
  };
  editorStore.setState((s) => ({
    ...s,
    sessionsByTrackId: { ...s.sessionsByTrackId, [trackId]: nextSession },
  }));
  draftAutosaver.scheduleTrackSave(trackId);
  return true;
}

export function redoTrackEdit(trackId: string): boolean {
  const cur = editorStore.getState().sessionsByTrackId[trackId];
  if (!cur || cur.future.length === 0) return false;
  const nextSnap = cur.future[0]!;
  const parsed = parseLyrics(nextSnap.rawText);
  const document = nextSnap.lineRoles ? attachLineRoles(parsed, nextSnap.lineRoles) : parsed;
  const roles = extractLineRoles(document);
  const nextSession: TrackEditorSession = {
    ...cur,
    rawText: nextSnap.rawText,
    document,
    lineRoles: roles,
    sourceLineRoles: nextSnap.lineRoles ?? roles,
    past: [...cur.past.slice(-(MAX_UNDO_DEPTH - 1)), { rawText: cur.rawText, lineRoles: cur.sourceLineRoles }],
    future: cur.future.slice(1),
    dirty: isDirty({ ...cur, rawText: nextSnap.rawText, lineRoles: roles }),
  };
  editorStore.setState((s) => ({
    ...s,
    sessionsByTrackId: { ...s.sessionsByTrackId, [trackId]: nextSession },
  }));
  draftAutosaver.scheduleTrackSave(trackId);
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
  const baseSession = buildSessionFromRaw(track, baselineRaw, baselineRaw, extractLineRoles(normalizeLyrics(track.activeLyrics)));
  editorStore.setState((s) => {
    const nextDrafts = { ...s.draftsByTrackId };
    delete nextDrafts[track.id];
    return {
      ...s,
      draftsByTrackId: nextDrafts,
      sessionsByTrackId: { ...s.sessionsByTrackId, [track.id]: baseSession },
    };
  });
  await draftAutosaver.flushTrack(track.id);
}

export async function saveTrackLyricsSession(
  track: TrackInfo,
  mode?: SaveMode,
): Promise<boolean> {
  if (editorStore.getState().savingTrackId !== null) return false;
  const session = ensureTrackEditorSession(track);
  let preserveCleanDraft = false;
  editorStore.setState((s) => ({ ...s, savingTrackId: track.id }));
  try {
    await draftAutosaver.flushTrack(track.id);
    const settings = uiStore.getState().settings;
    const outcome = await getElectronApi().saveTrackLyrics({
      filePath: track.filePath,
      rawLyrics: session.rawText,
      mode: mode ?? settings.saveMode,
      removeExtraLyricTags: settings.removeExtraLyricTags,
      createBackup: settings.createBackupOnWrite,
      lineRoles: session.sourceLineRoles,
    });

    if (!outcome.result.ok) {
      addToast('error', 'Save failed', outcome.result.errorMessage ?? 'Unable to save lyrics.');
      return false;
    }
    preserveCleanDraft = Boolean(outcome.result.warningMessage);

    const refreshedTrack = outcome.updatedTrack ?? { ...track, activeLyrics: session.document };
    const verifiedRaw = serializeLyrics(refreshedTrack.activeLyrics, { keepWordTimestamps: true });
    const cleanSession = buildSessionFromRaw(
      refreshedTrack,
      verifiedRaw,
      verifiedRaw,
      extractLineRoles(normalizeLyrics(refreshedTrack.activeLyrics)),
    );

    editorStore.setState((s) => {
      const current = s.sessionsByTrackId[track.id] ?? session;
      const submittedIsActive = verifiedRaw === serializeLyrics(session.document, { keepWordTimestamps: true })
        && sameRoles(cleanSession.lineRoles, extractLineRoles(normalizeLyrics(session.document)));
      const next = current === session && submittedIsActive
        ? cleanSession
        : { ...current, baselineRaw: verifiedRaw, baselineRoles: cleanSession.baselineRoles };
      return {
        ...s,
        sessionsByTrackId: { ...s.sessionsByTrackId, [track.id]: {
          ...next, past: current.past, future: current.future, dirty: isDirty(next),
        } },
      };
    });
    upsertLibraryTrack(refreshedTrack);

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
    if (!preserveCleanDraft || editorStore.getState().sessionsByTrackId[track.id]?.dirty) {
      await draftAutosaver.flushTrack(track.id);
    } else {
      draftAutosaver.cancelTrack(track.id);
    }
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
