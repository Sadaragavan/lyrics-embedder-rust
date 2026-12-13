import {
  DEFAULT_AI_SETTINGS,
  DEFAULT_PLAYER_LOOK,
  type AppSettings,
  type LayerRecordsWarningPayload,
  type PlayerLookConfig,
  type PriorityEntry,
  type ProviderConfig,
  type ProviderId,
  type ThemePreference,
} from '../../../shared/types';
import { getElectronApi } from '../services/electronBridge';
import { isAlwaysOn, isComingSoon, pinAlwaysOnRows } from '../features/providers/providerInfo';
import { createStore } from './createStore';

export type ActivityTab = 'studio' | 'batch' | 'removed' | 'settings';
export type StudioViewMode = 'stage' | 'timeline' | 'source' | 'discover';
export type ActiveDrawerKind = 'none' | 'ai' | 'tags' | 'workbench';

export interface ToastItem {
  id: string;
  variant: 'info' | 'success' | 'warning' | 'error';
  message: string;
  detail?: string;
}

export interface UiState {
  activityTab: ActivityTab;
  studioMode: StudioViewMode;
  activeDrawer: ActiveDrawerKind;
  batchCheckboxesVisible: boolean;
  commandPaletteOpen: boolean;
  sidebarWidthPx: number;
  settings: AppSettings;
  toasts: ToastItem[];
  layerWarning: LayerRecordsWarningPayload | null;
  ytmPromptOpen: boolean;
}

function createInitialSettingsFallback(): AppSettings {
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
    ytMusicShowSignInPrompt: true,
    aiConfig: { ...DEFAULT_AI_SETTINGS },
  };
}

export function resolveEffectiveTheme(pref: ThemePreference): 'dark' | 'light' {
  if (pref === 'light') return 'light';
  if (pref === 'dark') return 'dark';
  if (typeof window !== 'undefined' && typeof window.matchMedia === 'function') {
    return window.matchMedia('(prefers-color-scheme: light)').matches ? 'light' : 'dark';
  }
  return 'dark';
}

export function applyDocumentTheme(pref: ThemePreference): void {
  if (typeof document !== 'undefined') {
    document.documentElement.dataset['theme'] = resolveEffectiveTheme(pref);
  }
}

export const uiStore = createStore<UiState>({
  activityTab: 'studio',
  studioMode: 'stage',
  activeDrawer: 'none',
  batchCheckboxesVisible: false,
  commandPaletteOpen: false,
  sidebarWidthPx: 292,
  settings: createInitialSettingsFallback(),
  toasts: [],
  layerWarning: null,
  ytmPromptOpen: false,
});

export function setActivityTab(tab: ActivityTab): void {
  uiStore.setState((s) => ({ ...s, activityTab: tab }));
}

export function setStudioMode(mode: StudioViewMode): void {
  uiStore.setState((s) => ({ ...s, activityTab: 'studio', studioMode: mode }));
}

export function setActiveDrawer(drawer: ActiveDrawerKind): void {
  uiStore.setState((s) => ({ ...s, activeDrawer: drawer }));
}

export function toggleBatchCheckboxes(): void {
  uiStore.setState((s) => ({ ...s, batchCheckboxesVisible: !s.batchCheckboxesVisible }));
}

export function setCommandPaletteOpen(open: boolean): void {
  uiStore.setState((s) => ({ ...s, commandPaletteOpen: open }));
}

export function setYtmPromptOpen(open: boolean): void {
  uiStore.setState((s) => ({ ...s, ytmPromptOpen: open }));
}

export function setLayerWarning(warning: LayerRecordsWarningPayload | null): void {
  uiStore.setState((s) => ({ ...s, layerWarning: warning }));
}

export function addToast(
  variant: ToastItem['variant'],
  message: string,
  detail?: string,
): string {
  const id = `${Date.now()}-${Math.random().toString(36).slice(2, 7)}`;
  uiStore.setState((s) => ({
    ...s,
    toasts: [...s.toasts.slice(-4), { id, variant, message, detail }],
  }));
  return id;
}

export function dismissToast(id: string): void {
  uiStore.setState((s) => ({
    ...s,
    toasts: s.toasts.filter((t) => t.id !== id),
  }));
}

export function setSettingsSnapshot(settings: AppSettings): void {
  applyDocumentTheme(settings.theme);
  uiStore.setState((s) => ({
    ...s,
    settings,
  }));
}

export async function updateAppSettings(patch: Partial<AppSettings>): Promise<AppSettings> {
  const updated = await getElectronApi().updateSettings(patch);
  setSettingsSnapshot(updated);
  return updated;
}

/** Persists a new provider list, renumbering priority from its order. */
export async function patchProviders(next: readonly ProviderConfig[]): Promise<AppSettings> {
  return updateAppSettings({
    providers: next.map((p, idx) => ({ ...p, priority: idx + 1 })),
  });
}

/** Flips one provider's `enabled` flag without changing the order. */
export async function toggleProvider(id: ProviderId): Promise<AppSettings> {
  const { settings } = uiStore.getState();
  if (isAlwaysOn(id) || isComingSoon(id)) return settings;
  const { providers } = settings;
  return patchProviders(providers.map((p) => (p.id === id ? { ...p, enabled: !p.enabled } : p)));
}

export async function patchPriorityOrder(rows: readonly PriorityEntry[]): Promise<AppSettings> {
  return updateAppSettings({ priorityOrder: pinAlwaysOnRows(rows) });
}

export async function updatePlayerLook(patch: Partial<PlayerLookConfig>): Promise<AppSettings> {
  const current = uiStore.getState().settings.playerLook;
  return updateAppSettings({
    playerLook: { ...current, ...patch },
  });
}

export async function cycleThemePreference(): Promise<void> {
  const cur = uiStore.getState().settings.theme;
  const next: ThemePreference = cur === 'dark' ? 'light' : cur === 'light' ? 'system' : 'dark';
  await updateAppSettings({ theme: next });
}
