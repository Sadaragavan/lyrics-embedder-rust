import { isMultiLayerDocument } from '../../../shared/lyrics';
import type {
  LibraryScanPayload,
  LibraryScanStats,
  TrackInfo,
  TrackStatusFilter,
} from '../../../shared/types';
import { getElectronApi } from '../services/electronBridge';
import { createStore } from './createStore';
import { addToast, setSettingsSnapshot, setYtmPromptOpen } from './uiStore';

export interface LibraryState {
  folders: string[];
  tracks: TrackInfo[];
  selectedTrackId: string | null;
  checkedTrackIds: ReadonlySet<string>;
  searchFilterText: string;
  statusFilter: TrackStatusFilter;
  loading: boolean;
  scanning: boolean;
  lastScanStats: LibraryScanStats | null;
}

export const libraryStore = createStore<LibraryState>({
  folders: [],
  tracks: [],
  selectedTrackId: null,
  checkedTrackIds: new Set<string>(),
  searchFilterText: '',
  statusFilter: 'all',
  loading: false,
  scanning: false,
  lastScanStats: null,
});

export function getSelectedTrack(state: LibraryState = libraryStore.getState()): TrackInfo | null {
  if (!state.selectedTrackId) return null;
  return state.tracks.find((t) => t.id === state.selectedTrackId) ?? null;
}

export function selectTrack(trackId: string | null): void {
  libraryStore.setState((s) => ({ ...s, selectedTrackId: trackId }));
}

export function setLibrarySearchFilter(text: string): void {
  libraryStore.setState((s) => ({ ...s, searchFilterText: text }));
}

export function setLibraryStatusFilter(filter: TrackStatusFilter): void {
  libraryStore.setState((s) => ({ ...s, statusFilter: filter }));
}

export function toggleTrackBatchCheck(trackId: string): void {
  libraryStore.setState((s) => {
    const next = new Set(s.checkedTrackIds);
    if (next.has(trackId)) next.delete(trackId);
    else next.add(trackId);
    return { ...s, checkedTrackIds: next };
  });
}

export function setTracksChecked(trackIds: readonly string[], checked: boolean): void {
  libraryStore.setState((s) => {
    const next = new Set(s.checkedTrackIds);
    for (const id of trackIds) {
      if (checked) next.add(id);
      else next.delete(id);
    }
    return { ...s, checkedTrackIds: next };
  });
}

export function clearBatchChecks(): void {
  libraryStore.setState((s) => ({ ...s, checkedTrackIds: new Set<string>() }));
}

export function upsertLibraryTrack(updated: TrackInfo): void {
  libraryStore.setState((s) => ({
    ...s,
    tracks: s.tracks.map((t) => (t.id === updated.id ? updated : t)),
  }));
}

export function filterLibraryTracks(
  tracks: readonly TrackInfo[],
  query: string,
  statusFilter: TrackStatusFilter,
  draftTrackIds: ReadonlySet<string>,
): TrackInfo[] {
  const q = query.trim().toLowerCase();
  return tracks.filter((track) => {
    if (statusFilter === 'missing' && track.status.lyricType !== 'empty') return false;
    if (statusFilter === 'word' && track.status.lyricType !== 'word') return false;
    if (statusFilter === 'synced' && track.status.lyricType !== 'synced') return false;
    if (statusFilter === 'plain' && track.status.lyricType !== 'plain') return false;
    if (statusFilter === 'sidecar' && !track.status.hasSidecar) return false;
    if (statusFilter === 'draft' && !draftTrackIds.has(track.id)) return false;
    if (statusFilter === 'role_alert') {
      const hasAlert =
        isMultiLayerDocument(track.activeLyrics) &&
        track.layerRoleStatus !== undefined &&
        track.layerRoleStatus !== 'ok';
      if (!hasAlert) return false;
    }

    if (!q) return true;
    const hay = `${track.metadata.title} ${track.metadata.artist} ${track.metadata.album} ${track.fileName}`.toLowerCase();
    return hay.includes(q);
  });
}

function applyScanPayload(payload: LibraryScanPayload): void {
  libraryStore.setState((s) => {
    const validIds = new Set(payload.tracks.map((t) => t.id));
    const nextSelected =
      s.selectedTrackId && validIds.has(s.selectedTrackId)
        ? s.selectedTrackId
        : payload.tracks[0]?.id ?? null;
    const nextChecked = new Set(Array.from(s.checkedTrackIds).filter((id) => validIds.has(id)));
    return {
      ...s,
      folders: payload.folders,
      tracks: payload.tracks,
      selectedTrackId: nextSelected,
      checkedTrackIds: nextChecked,
      scanning: false,
      lastScanStats: payload.stats ?? null,
    };
  });
}

export async function addFolderViaDialog(): Promise<void> {
  libraryStore.setState((s) => ({ ...s, scanning: true }));
  try {
    const res = await getElectronApi().addFolderDialog();
    if (!res.canceled) {
      applyScanPayload(res);
      addToast('success', 'Folder added', `${res.tracks.length} tracks in library.`);
    } else {
      libraryStore.setState((s) => ({ ...s, scanning: false }));
    }
  } catch (err) {
    libraryStore.setState((s) => ({ ...s, scanning: false }));
    addToast('error', 'Failed to add folder', err instanceof Error ? err.message : String(err));
  }
}

export async function addFolderByPath(folderPath: string): Promise<void> {
  libraryStore.setState((s) => ({ ...s, scanning: true }));
  try {
    const res = await getElectronApi().addFolder(folderPath);
    applyScanPayload(res);
  } catch (err) {
    libraryStore.setState((s) => ({ ...s, scanning: false }));
    addToast('error', 'Failed to add folder', err instanceof Error ? err.message : String(err));
  }
}

export async function removeFolderByPath(folderPath: string): Promise<void> {
  libraryStore.setState((s) => ({ ...s, scanning: true }));
  try {
    const res = await getElectronApi().removeFolder(folderPath);
    applyScanPayload(res);
  } catch (err) {
    libraryStore.setState((s) => ({ ...s, scanning: false }));
    addToast('error', 'Failed to remove folder', err instanceof Error ? err.message : String(err));
  }
}

export async function rescanLibrary(full = false): Promise<void> {
  libraryStore.setState((s) => ({ ...s, scanning: true }));
  try {
    const api = getElectronApi();
    const res = full ? await api.fullRescanLibrary() : await api.rescanLibrary();
    applyScanPayload(res);
    if (res.stats) {
      addToast(
        'info',
        full ? 'Full rescan complete' : 'Rescan complete',
        `Scanned ${res.stats.scanned} files (${res.stats.added} added, ${res.stats.updated} updated).`,
      );
    }
  } catch (err) {
    libraryStore.setState((s) => ({ ...s, scanning: false }));
    addToast('error', 'Rescan failed', err instanceof Error ? err.message : String(err));
  }
}

export async function bootstrapRendererState(): Promise<{
  drafts: Record<string, import('../../../shared/types').DraftEntry>;
  draftRoles?: Record<string, import('../../../shared/types').LyricLayerRole[][]>;
}> {
  libraryStore.setState((s) => ({ ...s, loading: true }));
  const state = await getElectronApi().getLibraryState();
  if (state.draftWarning) addToast('warning', 'Drafts could not be loaded', state.draftWarning);
  setSettingsSnapshot(state.settings);
  if (state.settings.ytMusicShowSignInPrompt && !state.settings.hasYtMusicCookies) {
    setYtmPromptOpen(true);
  }
  libraryStore.setState((s) => ({
    ...s,
    folders: state.folders,
    tracks: state.tracks,
    selectedTrackId: state.tracks[0]?.id ?? null,
    loading: false,
  }));
  return {
    drafts: state.drafts,
    draftRoles: state.draftRoles,
  };
}
