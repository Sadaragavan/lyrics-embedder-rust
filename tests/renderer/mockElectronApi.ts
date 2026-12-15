import { vi } from 'vitest';
import type { AppSettings, ElectronApi, TrackInfo } from '../../src/shared/types';
import { DEFAULT_AI_SETTINGS, DEFAULT_PLAYER_LOOK } from '../../src/shared/types';

export function makeRendererDefaultSettings(): AppSettings {
  return {
    saveMode: 'embedded',
    keepWordTimestamps: true,
    includeLocalSidecar: true,
    defaultTextSize: 'sm',
    durationToleranceSec: 5,
    removeExtraLyricTags: true,
    createBackupOnWrite: false,
    useSecureDns: false,
    theme: 'dark',
    playerLook: { ...DEFAULT_PLAYER_LOOK },
    providers: [],
    hasMusixmatchToken: false,
    hasBoiduApiKey: false,
    boiduBaseUrl: 'https://api.betterlyrics.org',
    hasNeteaseCookie: false,
    hasAiApiKey: false,
    hasYtMusicCookies: false,
    ytMusicShowSignInPrompt: false,
    aiConfig: { ...DEFAULT_AI_SETTINGS },
  };
}

export function createMockElectronApi(overrides?: Partial<ElectronApi>): ElectronApi {
  let settingsState = makeRendererDefaultSettings();
  const base: ElectronApi = {
    getLibraryState: vi.fn(async () => ({
      folders: [],
      tracks: [] as TrackInfo[],
      settings: settingsState,
      drafts: {},
    })),
    addFolderDialog: vi.fn(async () => ({ canceled: true, folders: [], tracks: [] })),
    addFolder: vi.fn(async (p) => ({ folders: [p], tracks: [] })),
    removeFolder: vi.fn(async () => ({ folders: [], tracks: [] })),
    rescanLibrary: vi.fn(async () => ({ folders: [], tracks: [] })),
    fullRescanLibrary: vi.fn(async () => ({ folders: [], tracks: [] })),
    saveTrackLyrics: vi.fn(async (req) => ({
      result: {
        ok: true,
        filePath: req.filePath,
        sidecarLrcPath: null,
        wroteEmbedded: true,
        wroteSidecar: false,
        verifiedType: 'synced' as const,
      },
    })),
    confirmLayerRoles: vi.fn(async () => {
      throw new Error('Not mocked');
    }),
    importLrcDialog: vi.fn(async () => ({ canceled: true })),
    exportLyrics: vi.fn(async () => ({ canceled: true })),
    aiTransformLyrics: vi.fn(async (req) => ({ trackId: req.trackId, mode: req.mode, lines: [] })),
    loadDrafts: vi.fn(async () => ({})),
    saveDraft: vi.fn(async () => undefined),
    deleteDraft: vi.fn(async () => undefined),
    getBatchPlan: vi.fn(async () => ({
      machine: { logicalCores: 8, totalMemoryMb: 7680, freeMemoryMb: 3500 },
      options: [
        { id: 'gentle', label: 'Gentle', parallelTracks: 1, description: 'One song at a time.' },
        { id: 'balanced', label: 'Balanced', parallelTracks: 4, description: 'Several at once.' },
        { id: 'fast', label: 'Fast', parallelTracks: 8, description: 'As many as it suits.' },
      ],
      maxParallelTracks: 8,
      recommendedId: 'balanced',
      reason: 'Plenty of memory and processor threads.',
    })),
    batchFetchLyrics: vi.fn(async () => []),
    batchCancelFetch: vi.fn(async () => undefined),
    batchSaveLyrics: vi.fn(async () => []),
    onBatchProgress: vi.fn(() => () => undefined),
    onBatchTrack: vi.fn(() => () => undefined),
    onMenuAction: vi.fn(() => () => undefined),
    searchLyrics: vi.fn(async (req) => ({
      trackId: req.trackId,
      requestId: req.requestId,
      results: [],
      mergedCandidates: [],
      localSidecar: null,
    })),
    cancelSearch: vi.fn(async () => false),
    retryProviderSearch: vi.fn(async (req) => ({
      result: { provider: req.provider, ok: true, candidates: [], elapsedMs: 1 },
      mergedCandidates: req.existingCandidates ?? [],
    })),
    onSearchProviderResult: vi.fn(() => () => undefined),
    updateSettings: vi.fn(async (patch) => {
      settingsState = { ...settingsState, ...patch };
      return settingsState;
    }),
    resetSettings: vi.fn(async () => {
      settingsState = makeRendererDefaultSettings();
      return settingsState;
    }),
    getSecretsStatus: vi.fn(async () => ({
      hasMusixmatchToken: false,
      hasBoiduApiKey: false,
      hasNeteaseCookie: false,
      hasAiApiKey: false,
      hasYtMusicCookies: false,
    })),
    setSecret: vi.fn(async () => settingsState),
    deleteSecret: vi.fn(async () => settingsState),
    onBeforeSaveUnload: vi.fn(() => () => undefined),
    ackSaveUnload: vi.fn(async () => undefined),
    getTrackMediaUrl: vi.fn((trackId) => `media://track/${encodeURIComponent(trackId)}`),
    getBlockedNetworkRequests: vi.fn(async () => ({ requests: [] })),
    onLayerRecordsWarning: vi.fn(() => () => undefined),
    isE2ETestMode: vi.fn(() => false),
    searchYtMusicVideoId: vi.fn(async () => ({ candidates: [] })),
    confirmYtMusicVideoId: vi.fn(async () => undefined),
    clearYtMusicVideoId: vi.fn(async () => undefined),
    getYtMusicVideoId: vi.fn(async () => null),
    ytMusicSignIn: vi.fn(async () => ({ signedIn: false, settings: settingsState })),
    ytMusicSignOut: vi.fn(async () => settingsState),
    ytMusicGetAuthStatus: vi.fn(async () => ({ signedIn: false, showPrompt: false })),
    ytMusicSetShowPrompt: vi.fn(async () => undefined),
    ytMusicCancelSignIn: vi.fn(async () => undefined),
    fetchMusixmatchToken: vi.fn(async () => ({ fetched: true, settings: settingsState })),
    musixmatchSignIn: vi.fn(async () => ({ signedIn: false, settings: settingsState })),
    musixmatchCancelSignIn: vi.fn(async () => undefined),
    neteaseSignIn: vi.fn(async () => ({ signedIn: false, settings: settingsState })),
    neteaseCancelSignIn: vi.fn(async () => undefined),
    neteaseSignOut: vi.fn(async () => settingsState),
    listRemovedLyrics: vi.fn(async () => []),
    removeLyric: vi.fn(async () => []),
    restoreRemovedLyrics: vi.fn(async () => []),
    restoreAllRemovedLyrics: vi.fn(async () => []),
  };
  return { ...base, ...overrides };
}
