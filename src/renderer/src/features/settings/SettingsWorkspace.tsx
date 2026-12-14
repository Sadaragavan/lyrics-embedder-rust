import { useEffect, useState } from 'react';
import {
  ArrowDown,
  ArrowUp,
  KeyRound,
  Library,
  ListOrdered,
  RotateCcw,
  Save,
  ShieldCheck,
  SlidersHorizontal,
  Sparkles,
  Trash2,
} from 'lucide-react';
import type {
  LyricTextSize,
  SaveMode,
  SecretKeyName,
  ThemePreference,
} from '../../../../shared/types';
import { getElectronApi, reportClientLog } from '../../services/electronBridge';
import { useStore } from '../../stores/createStore';
import {
  addToast,
  setSettingsSnapshot,
  uiStore,
  patchPriorityOrder,
  toggleProvider,
  updateAppSettings,
} from '../../stores/uiStore';
import { ConfirmDialog } from '../dialogs/ConfirmDialog';
import { TYPE_BADGE_CLASS } from '../discover/typeBadge';
import {
  FORMAT_LABELS,
  isComingSoon,
  PROVIDER_AVAILABILITY,
  PROVIDER_LABELS,
  providerFormats,
  resolvePriorityOrder,
} from '../providers/providerInfo';
import { SettingsSection, Switch } from './controls';
import { useSettingsSections, type SectionId } from './useSettingsSections';

interface SecretFieldMeta {
  key: Exclude<SecretKeyName, 'ytMusicCookies'>;
  label: string;
  hasKey: 'hasMusixmatchToken' | 'hasBoiduApiKey' | 'hasNeteaseCookie' | 'hasAiApiKey';
  placeholder: string;
}

const QUICK_LINKS: ReadonlyArray<readonly [SectionId, string]> = [
  ['general', 'Playback'],
  ['sources', 'Sources'],
  ['priority', 'Priority'],
  ['accounts', 'Accounts'],
  ['ai', 'AI'],
];

const SAVE_MODE_LABELS: Record<SaveMode, string> = {
  embedded: 'Embedded tag',
  sidecar: '.lrc sidecar',
  both: 'Tag and sidecar',
};

const THEME_LABELS: Record<ThemePreference, string> = {
  dark: 'Graphite Dark',
  light: 'Light',
  system: 'Match Windows',
};

const SECRET_FIELDS: readonly SecretFieldMeta[] = [
  {
    key: 'musixmatchToken',
    label: 'Musixmatch User Token',
    hasKey: 'hasMusixmatchToken',
    placeholder: 'Paste usertoken or musixmatchUserToken cookie JSON (write-only)...',
  },
  {
    key: 'boiduApiKey',
    label: 'Boidu API Key',
    hasKey: 'hasBoiduApiKey',
    placeholder: 'Optional X-API-Key (self-hosted only, write-only)...',
  },
  {
    key: 'neteaseCookie',
    label: 'NetEase MUSIC_U Cookie',
    hasKey: 'hasNeteaseCookie',
    placeholder: 'Paste MUSIC_U value or Cookie: MUSIC_U=... (write-only)...',
  },
  {
    key: 'aiApiKey',
    label: 'OpenAI-Compatible AI API Key',
    hasKey: 'hasAiApiKey',
    placeholder: 'sk-... (write-only)...',
  },
];

/** Settings workspace covering tagging, providers (with Limusic disclosure), encrypted secrets, AI, and reset. */
export function SettingsWorkspace() {
  const settings = useStore(uiStore, (s) => s.settings);

  const [secretInputs, setSecretInputs] = useState<Record<string, string>>({});
  const [boiduBaseUrl, setBoiduBaseUrl] = useState(
    settings.boiduBaseUrl || 'https://api.betterlyrics.org',
  );
  const [aiBaseUrl, setAiBaseUrl] = useState(settings.aiConfig.baseUrl);
  const [aiModel, setAiModel] = useState(settings.aiConfig.model);
  const [aiLang, setAiLang] = useState(settings.aiConfig.targetLanguage);
  const [confirmReset, setConfirmReset] = useState(false);
  const [ytmBusy, setYtmBusy] = useState(false);
  const [mxmBrowserBusy, setMxmBrowserBusy] = useState(false);
  const [neteaseBusy, setNeteaseBusy] = useState(false);
  const sections = useSettingsSections();
  const [jumpTo, setJumpTo] = useState<SectionId | null>(null);

  // Scrolls only once the card has opened, so there is room to bring it to the top.
  useEffect(() => {
    if (!jumpTo) return;
    const card = document.getElementById(`settings-card-${jumpTo}`);
    card?.scrollIntoView?.({ behavior: 'smooth', block: 'start' });
    card?.querySelector('button')?.focus({ preventScroll: true });
    setJumpTo(null);
  }, [jumpTo]);

  useEffect(() => {
    setBoiduBaseUrl(settings.boiduBaseUrl || 'https://api.betterlyrics.org');
  }, [settings.boiduBaseUrl]);

  useEffect(() => {
    setAiBaseUrl(settings.aiConfig.baseUrl);
    setAiModel(settings.aiConfig.model);
    setAiLang(settings.aiConfig.targetLanguage);
  }, [settings.aiConfig.baseUrl, settings.aiConfig.model, settings.aiConfig.targetLanguage]);

  const priorityRows = resolvePriorityOrder(settings.priorityOrder, settings.providers);
  const switchedOn = new Set(
    settings.providers.filter((p) => p.enabled && !isComingSoon(p.id)).map((p) => p.id),
  );
  // Rows of switched-off sources keep their place but are not listed.
  const shownRows = priorityRows.filter((row) => switchedOn.has(row.provider));
  const topRow = shownRows[0];
  const savedKeys = SECRET_FIELDS.filter((field) => settings[field.hasKey]).length;

  const moveRow = (index: number, delta: -1 | 1): void => {
    const row = shownRows[index];
    const other = shownRows[index + delta];
    if (!row || !other) return;
    const next = [...priorityRows];
    next[priorityRows.indexOf(row)] = other;
    next[priorityRows.indexOf(other)] = row;
    void patchPriorityOrder(next);
  };

  const handleSaveSecret = async (key: SecretFieldMeta['key']): Promise<void> => {
    const rawVal = secretInputs[key] ?? '';
    if (!rawVal.trim()) return;
    try {
      const next = await getElectronApi().setSecret({ key, value: rawVal });
      setSettingsSnapshot(next);
      setSecretInputs((prev) => ({ ...prev, [key]: '' }));
      addToast('success', 'Saved encrypted credential');
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      addToast('error', 'Invalid credential', msg);
    }
  };

  const handleDeleteSecret = async (key: SecretFieldMeta['key']): Promise<void> => {
    try {
      const next = await getElectronApi().deleteSecret(key);
      setSettingsSnapshot(next);
      addToast('info', 'Removed stored credential');
    } catch (err) {
      addToast(
        'error',
        'Failed to remove credential',
        err instanceof Error ? err.message : String(err),
      );
    }
  };

  const handleMxmBrowserSignIn = async (): Promise<void> => {
    setMxmBrowserBusy(true);
    try {
      const res = await getElectronApi().musixmatchSignIn();
      setSettingsSnapshot(res.settings);
      if (res.signedIn) {
        addToast('success', 'Captured Musixmatch user token');
      }
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      reportClientLog('error', 'mxm-ui', `Musixmatch sign-in error: ${msg}`);
      addToast('error', 'Musixmatch browser sign-in failed', msg);
    } finally {
      setMxmBrowserBusy(false);
    }
  };

  const handleNeteaseSignIn = async (): Promise<void> => {
    setNeteaseBusy(true);
    try {
      const res = await getElectronApi().neteaseSignIn();
      setSettingsSnapshot(res.settings);
      if (res.signedIn) {
        addToast('success', 'Signed in to NetEase Cloud Music');
      }
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      reportClientLog('error', 'netease-ui', `NetEase sign-in error: ${msg}`);
      addToast('error', 'NetEase browser sign-in failed', msg);
    } finally {
      setNeteaseBusy(false);
    }
  };

  const handleSaveBoiduBaseUrl = async (): Promise<void> => {
    try {
      const updated = await updateAppSettings({
        boiduBaseUrl: boiduBaseUrl.trim() || 'https://api.betterlyrics.org',
      });
      setBoiduBaseUrl(updated.boiduBaseUrl);
      addToast('success', 'Saved Boidu base URL');
    } catch (err) {
      addToast(
        'error',
        'Invalid Boidu base URL',
        err instanceof Error ? err.message : String(err),
      );
    }
  };

  const handleSaveAiConfig = async (): Promise<void> => {
    try {
      await updateAppSettings({
        aiConfig: {
          baseUrl: aiBaseUrl.trim(),
          model: aiModel.trim(),
          targetLanguage: aiLang.trim() || 'English',
        },
      });
      addToast('success', 'Saved AI configuration');
    } catch (err) {
      addToast('error', 'Invalid AI configuration', err instanceof Error ? err.message : String(err));
    }
  };

  const handleResetDefaults = async (): Promise<void> => {
    setConfirmReset(false);
    const defaults = await getElectronApi().resetSettings();
    setSettingsSnapshot(defaults);
    setBoiduBaseUrl(defaults.boiduBaseUrl);
    setAiBaseUrl(defaults.aiConfig.baseUrl);
    setAiModel(defaults.aiConfig.model);
    setAiLang(defaults.aiConfig.targetLanguage);
    addToast('info', 'Settings reset to defaults');
  };

  return (
    <section
      aria-label="Settings"
      data-testid="workspace-settings"
      className="h-full overflow-y-auto bg-[var(--bg-app)]"
    >
      <div className="sticky top-0 z-20 border-b border-[var(--border-subtle)] bg-[var(--bg-app)] px-6 py-3">
        <div className="mx-auto flex max-w-4xl flex-wrap items-center justify-between gap-2">
          <h1 className="text-base font-semibold text-[var(--text-primary)]">Settings</h1>
          <div className="flex items-center gap-2">
            <button
              type="button"
              onClick={sections.toggleAll}
              className="rounded-md border border-[var(--border-strong)] px-3 py-1.5 text-xs text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
            >
              {sections.allOpen ? 'Collapse all' : 'Expand all'}
            </button>
            <button
              type="button"
              onClick={() => setConfirmReset(true)}
              data-testid="settings-reset-btn"
              className="inline-flex items-center gap-1.5 rounded-md border border-[var(--border-strong)] px-3 py-1.5 text-xs text-[var(--text-secondary)] hover:text-[var(--status-error)]"
            >
              <RotateCcw className="h-3.5 w-3.5" aria-hidden="true" />
              <span>Reset Defaults</span>
            </button>
          </div>
        </div>
        <nav aria-label="Quick access" className="mx-auto mt-2 flex max-w-4xl flex-wrap gap-1.5">
          {QUICK_LINKS.map(([id, label]) => (
            <button
              key={id}
              type="button"
              onClick={() => {
                sections.openSection(id);
                setJumpTo(id);
              }}
              className="rounded-full border border-[var(--border-subtle)] bg-[var(--bg-surface)] px-3 py-1 text-xs text-[var(--text-secondary)] hover:border-[var(--accent)] hover:text-[var(--accent)]"
            >
              {label}
            </button>
          ))}
        </nav>
      </div>

      <div className="mx-auto max-w-4xl space-y-3 p-6">
        <SettingsSection
          id="general"
          icon={SlidersHorizontal}
          title="Tagging & playback"
          summary={`${SAVE_MODE_LABELS[settings.saveMode]} · ${THEME_LABELS[settings.theme]} · match within ${settings.durationToleranceSec}s`}
          open={sections.open.general}
          onToggle={() => sections.toggle('general')}
        >
          <div className="grid gap-3 sm:grid-cols-2 text-xs">
            <label className="space-y-1">
              <span className="text-[var(--text-secondary)]">Default Save Mode</span>
              <select
                value={settings.saveMode}
                onChange={(e) => void updateAppSettings({ saveMode: e.target.value as SaveMode })}
                aria-label="Default Save Mode"
                className="w-full rounded-md border border-[var(--border-subtle)] bg-[var(--bg-input)] px-2.5 py-1.5 text-[var(--text-primary)] focus:border-[var(--border-focus)] focus:outline-none"
              >
                <option value="embedded">Embedded Tag Only (Poweramp)</option>
                <option value="sidecar">UTF-8 .lrc Sidecar Only</option>
                <option value="both">Embedded Tag + .lrc Sidecar</option>
              </select>
            </label>

            <label className="space-y-1">
              <span className="text-[var(--text-secondary)]">Theme</span>
              <select
                value={settings.theme}
                onChange={(e) => void updateAppSettings({ theme: e.target.value as ThemePreference })}
                aria-label="Theme"
                className="w-full rounded-md border border-[var(--border-subtle)] bg-[var(--bg-input)] px-2.5 py-1.5 text-[var(--text-primary)] focus:border-[var(--border-focus)] focus:outline-none"
              >
                <option value="dark">Graphite Dark</option>
                <option value="light">Light</option>
                <option value="system">Match Windows System</option>
              </select>
            </label>

            <label className="space-y-1">
              <span className="text-[var(--text-secondary)]">Stage Default Text Size</span>
              <select
                value={settings.defaultTextSize}
                onChange={(e) =>
                  void updateAppSettings({ defaultTextSize: e.target.value as LyricTextSize })
                }
                aria-label="Stage Default Text Size"
                className="w-full rounded-md border border-[var(--border-subtle)] bg-[var(--bg-input)] px-2.5 py-1.5 text-[var(--text-primary)] focus:border-[var(--border-focus)] focus:outline-none"
              >
                <option value="sm">Small (Compact)</option>
                <option value="md">Medium</option>
                <option value="lg">Large</option>
              </select>
            </label>

            <label className="space-y-1">
              <span className="text-[var(--text-secondary)]">Duration Match Tolerance (sec)</span>
              <input
                type="number"
                min={0}
                max={60}
                value={settings.durationToleranceSec}
                onChange={(e) => {
                  const val = Math.max(0, Math.min(60, Number(e.target.value) || 0));
                  void updateAppSettings({ durationToleranceSec: val });
                }}
                aria-label="Duration Match Tolerance"
                className="w-full rounded-md border border-[var(--border-subtle)] bg-[var(--bg-input)] px-2.5 py-1.5 font-mono text-[var(--text-primary)] focus:border-[var(--border-focus)] focus:outline-none"
              />
            </label>
          </div>

          <div className="grid gap-2 border-t border-[var(--border-subtle)] pt-3 text-xs text-[var(--text-primary)] sm:grid-cols-2">
            <label className="flex items-center gap-2">
              <Switch
                checked={settings.keepWordTimestamps}
                onChange={(checked) => void updateAppSettings({ keepWordTimestamps: checked })}
              />
              <span>Keep inline &lt;mm:ss.xx&gt; word timestamps</span>
            </label>
            <label className="flex items-center gap-2">
              <Switch
                checked={settings.includeLocalSidecar}
                onChange={(checked) => void updateAppSettings({ includeLocalSidecar: checked })}
              />
              <span>Include local .lrc sidecars during search</span>
            </label>
            <label className="flex items-center gap-2">
              <Switch
                checked={settings.removeExtraLyricTags}
                onChange={(checked) => void updateAppSettings({ removeExtraLyricTags: checked })}
              />
              <span>Remove secondary USLT &amp; freeform LYRICS* atoms on save</span>
            </label>
            <label className="flex items-center gap-2">
              <Switch
                checked={settings.createBackupOnWrite}
                onChange={(checked) => void updateAppSettings({ createBackupOnWrite: checked })}
              />
              <span>Create .bak backups before modifying audio tags</span>
            </label>
            <label className="flex items-center gap-2">
              <Switch
                checked={settings.useSecureDns}
                onChange={(checked) => void updateAppSettings({ useSecureDns: checked })}
              />
              <span>Use secure DNS (DoH) resolver for HTTPS requests</span>
            </label>
          </div>
        </SettingsSection>

        <SettingsSection
          id="sources"
          icon={Library}
          title="Lyric sources"
          summary={`${switchedOn.size} switched on`}
          open={sections.open.sources}
          onToggle={() => sections.toggle('sources')}
        >
          <div className="grid gap-2 sm:grid-cols-2">
            {settings.providers.map((prov) => {
              const comingSoon = isComingSoon(prov.id);
              const on = prov.enabled && !comingSoon;
              return (
                <div
                  key={prov.id}
                  data-testid={`provider-row-${prov.id}`}
                  className={`space-y-1.5 rounded-lg border bg-[var(--bg-input)] p-3 text-xs ${
                    on
                      ? 'border-[var(--border-strong)]'
                      : 'border-dashed border-[var(--border-subtle)]'
                  }`}
                >
                  <label className="flex items-center gap-2 font-medium text-[var(--text-primary)]">
                    <Switch
                      checked={on}
                      disabled={comingSoon}
                      label={`Enable ${prov.id}`}
                      onChange={() => void toggleProvider(prov.id)}
                    />
                    <span className="min-w-0 flex-1 truncate">
                      {PROVIDER_LABELS[prov.id] ?? prov.id}
                    </span>
                    {comingSoon && (
                      <span className="rounded border border-[var(--border-strong)] px-1.5 text-[10px] text-[var(--text-secondary)]">
                        Coming soon
                      </span>
                    )}
                  </label>
                  <div className="flex flex-wrap gap-1">
                    {providerFormats(prov.id).map((format) => (
                      <span
                        key={format}
                        className={`rounded px-1.5 py-0.5 text-[10px] ${TYPE_BADGE_CLASS[format]}`}
                      >
                        {FORMAT_LABELS[format]}
                      </span>
                    ))}
                  </div>
                  <p
                    data-testid={prov.id === 'limusic' ? 'limusic-privacy-note' : undefined}
                    className="text-[11px] text-[var(--text-secondary)]"
                  >
                    {PROVIDER_AVAILABILITY[prov.id]}
                  </p>
                </div>
              );
            })}
          </div>
        </SettingsSection>

        <SettingsSection
          id="priority"
          icon={ListOrdered}
          title="Result priority"
          summary={
            topRow
              ? `First: ${PROVIDER_LABELS[topRow.provider]}, ${FORMAT_LABELS[topRow.format].toLowerCase()}`
              : 'No sources switched on'
          }
          open={sections.open.priority}
          onToggle={() => sections.toggle('priority')}
        >
          <p className="text-[11px] text-[var(--text-secondary)]">
            Among likely matches, the highest row wins. Only sources that are switched on are listed.
          </p>

          <ol className="max-h-96 space-y-1 overflow-y-auto pr-1">
            {shownRows.map((row, index) => {
              const name = `${row.provider} ${FORMAT_LABELS[row.format].toLowerCase()}`;
              return (
                <li
                  key={`${row.provider}-${row.format}`}
                  data-testid={`priority-row-${row.provider}-${row.format}`}
                  className="flex items-center gap-2 rounded-md border border-[var(--border-subtle)] bg-[var(--bg-input)] px-3 py-1 text-xs text-[var(--text-primary)]"
                >
                  <span className="w-6 font-mono text-[10px] text-[var(--text-muted)]">
                    {index + 1}
                  </span>
                  <span className="min-w-0 flex-1 truncate">{PROVIDER_LABELS[row.provider]}</span>
                  <span
                    className={`rounded px-1.5 py-0.5 text-[10px] ${TYPE_BADGE_CLASS[row.format]}`}
                  >
                    {FORMAT_LABELS[row.format]}
                  </span>
                  <button
                    type="button"
                    disabled={index === 0}
                    onClick={() => moveRow(index, -1)}
                    aria-label={`Move ${name} up`}
                    className="rounded p-1 text-[var(--text-muted)] hover:bg-[var(--bg-hover)] hover:text-[var(--text-primary)] disabled:opacity-30"
                  >
                    <ArrowUp className="h-3.5 w-3.5" aria-hidden="true" />
                  </button>
                  <button
                    type="button"
                    disabled={index === shownRows.length - 1}
                    onClick={() => moveRow(index, 1)}
                    aria-label={`Move ${name} down`}
                    className="rounded p-1 text-[var(--text-muted)] hover:bg-[var(--bg-hover)] hover:text-[var(--text-primary)] disabled:opacity-30"
                  >
                    <ArrowDown className="h-3.5 w-3.5" aria-hidden="true" />
                  </button>
                </li>
              );
            })}
          </ol>
        </SettingsSection>

        <SettingsSection
          id="accounts"
          icon={KeyRound}
          title="Accounts & keys"
          summary={`YouTube Music ${settings.hasYtMusicCookies ? 'signed in' : 'signed out'} · ${savedKeys} of ${SECRET_FIELDS.length} keys saved`}
          open={sections.open.accounts}
          onToggle={() => sections.toggle('accounts')}
        >
          <div className="rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-input)] p-3 text-xs">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div className="flex items-center gap-2">
                <ShieldCheck
                  className={`h-4 w-4 ${
                    settings.hasYtMusicCookies
                      ? 'text-[var(--status-ok)]'
                      : 'text-[var(--text-muted)]'
                  }`}
                  aria-hidden="true"
                />
                <div>
                  <div className="font-medium text-[var(--text-primary)]">YouTube Music Account</div>
                  <div className="text-[11px] text-[var(--text-secondary)]">
                    {settings.hasYtMusicCookies
                      ? 'Signed in (cookies stored encrypted in main process)'
                      : 'Not signed in — public INNERTUBE lookups only'}
                  </div>
                </div>
              </div>

              <div className="flex items-center gap-2">
                {settings.hasYtMusicCookies ? (
                  <button
                    type="button"
                    onClick={() => {
                      void getElectronApi()
                        .ytMusicSignOut()
                        .then((updated) => {
                          setSettingsSnapshot(updated);
                          addToast('info', 'Signed out of YouTube Music');
                        })
                        .catch((err) => {
                          addToast(
                            'error',
                            'Sign-out failed',
                            err instanceof Error ? err.message : String(err),
                          );
                        });
                    }}
                    className="rounded-md border border-[var(--border-strong)] px-3 py-1 text-xs text-[var(--status-error)] hover:bg-[var(--status-error-soft)]"
                  >
                    Sign Out
                  </button>
                ) : ytmBusy ? (
                  <button
                    type="button"
                    onClick={() => {
                      void getElectronApi().ytMusicCancelSignIn();
                      setYtmBusy(false);
                    }}
                    className="rounded-md border border-[var(--border-strong)] px-3 py-1 text-xs text-[var(--status-error)] hover:bg-[var(--status-error-soft)]"
                  >
                    Cancel Sign-In
                  </button>
                ) : (
                  <button
                    type="button"
                    onClick={() => {
                      setYtmBusy(true);
                      void getElectronApi()
                        .ytMusicSignIn()
                        .then((res) => {
                          setSettingsSnapshot(res.settings);
                          if (res.signedIn) {
                            addToast('success', 'Signed in to YouTube Music');
                          }
                        })
                        .catch((err) => {
                          const msg = err instanceof Error ? err.message : String(err);
                          reportClientLog('error', 'ytm-ui', `Settings sign-in error: ${msg}`);
                          addToast('error', 'YouTube Music sign-in failed', msg);
                        })
                        .finally(() => {
                          setYtmBusy(false);
                        });
                    }}
                    className="rounded-md bg-[var(--accent)] px-3 py-1 text-xs font-semibold text-[var(--text-inverse)] hover:bg-[var(--accent-hover)]"
                  >
                    Sign in with Browser
                  </button>
                )}
              </div>
            </div>

            <label className="mt-2.5 flex items-center gap-2 text-[11px] text-[var(--text-secondary)]">
              <input
                type="checkbox"
                checked={settings.ytMusicShowSignInPrompt}
                onChange={(e) => {
                  const checked = e.target.checked;
                  void getElectronApi().ytMusicSetShowPrompt(checked);
                  setSettingsSnapshot({ ...settings, ytMusicShowSignInPrompt: checked });
                }}
                className="accent-[var(--accent)]"
              />
              <span>Show sign-in prompt on launch when not signed in</span>
            </label>
          </div>

          <div className="space-y-2">
            {/* Self-Hosted Boidu Base URL */}
            <div className="rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-input)] p-3 text-xs space-y-2">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <div>
                  <div className="font-medium text-[var(--text-primary)]">
                    Self-Hosted Boidu / Better Lyrics Base URL
                  </div>
                  <div className="text-[11px] text-[var(--text-secondary)]">
                    Cached tracks on api.betterlyrics.org are public and keyless. Set a custom URL +
                    X-API-Key below only for a self-hosted better-lyrics/api server.
                  </div>
                </div>
              </div>
              <div className="flex flex-wrap items-center gap-1.5">
                <input
                  type="url"
                  value={boiduBaseUrl}
                  onChange={(e) => setBoiduBaseUrl(e.target.value)}
                  placeholder="https://api.betterlyrics.org"
                  aria-label="Self-Hosted Boidu Base URL"
                  className="min-w-[240px] flex-1 rounded border border-[var(--border-subtle)] bg-[var(--bg-surface)] px-2.5 py-1 font-mono text-xs text-[var(--text-primary)] focus:border-[var(--border-focus)] focus:outline-none"
                />
                <button
                  type="button"
                  onClick={() => void handleSaveBoiduBaseUrl()}
                  aria-label="Save Self-Hosted Boidu Base URL"
                  className="inline-flex items-center gap-1 rounded bg-[var(--accent-soft)] px-2.5 py-1 text-xs font-medium text-[var(--accent)] hover:bg-[var(--accent)] hover:text-[var(--text-inverse)]"
                >
                  <Save className="h-3 w-3" aria-hidden="true" />
                  <span>Save URL</span>
                </button>
              </div>
            </div>

            {SECRET_FIELDS.map((field) => {
              const configured = settings[field.hasKey];
              const inputVal = secretInputs[field.key] ?? '';
              return (
                <div
                  key={field.key}
                  className="flex flex-col gap-2 rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-input)] px-3 py-2.5 text-xs"
                >
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <div className="min-w-[180px] flex-1">
                      <div className="flex items-center gap-2">
                        <span className="font-medium text-[var(--text-primary)]">{field.label}</span>
                        <span
                          className={`rounded px-1.5 py-0.5 text-[10px] font-medium ${
                            configured
                              ? 'bg-[var(--status-ok-soft)] text-[var(--status-ok)]'
                              : 'bg-[var(--bg-elevated)] text-[var(--text-muted)]'
                          }`}
                        >
                          {configured ? 'Configured' : 'Not set'}
                        </span>
                      </div>
                    </div>

                    <div className="flex flex-1 min-w-[240px] items-center gap-1.5">
                      <input
                        type="password"
                        value={inputVal}
                        onChange={(e) =>
                          setSecretInputs((prev) => ({ ...prev, [field.key]: e.target.value }))
                        }
                        placeholder={field.placeholder}
                        aria-label={field.label}
                        className="min-w-0 flex-1 rounded border border-[var(--border-subtle)] bg-[var(--bg-surface)] px-2 py-1 font-mono text-xs text-[var(--text-primary)] focus:border-[var(--border-focus)] focus:outline-none"
                      />
                      <button
                        type="button"
                        disabled={!inputVal.trim()}
                        onClick={() => void handleSaveSecret(field.key)}
                        aria-label={`Save ${field.label}`}
                        className="rounded bg-[var(--accent-soft)] px-2.5 py-1 text-xs font-medium text-[var(--accent)] hover:bg-[var(--accent)] hover:text-[var(--text-inverse)] disabled:opacity-40"
                      >
                        Save
                      </button>
                      {configured && (
                        <button
                          type="button"
                          onClick={() => void handleDeleteSecret(field.key)}
                          aria-label={`Remove ${field.label}`}
                          className="rounded p-1 text-[var(--text-muted)] hover:bg-[var(--status-error-soft)] hover:text-[var(--status-error)]"
                        >
                          <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
                        </button>
                      )}
                    </div>
                  </div>

                  {field.key === 'musixmatchToken' && (
                    <div className="flex flex-wrap items-center justify-between gap-2 border-t border-[var(--border-subtle)] pt-2">
                      <span className="text-[11px] text-[var(--text-secondary)]">
                        Musixmatch search is coming soon; signing in has no effect yet.
                        Sign in on www.musixmatch.com via Browser Sign-In (prefers mxm-com-v1.0) or
                        paste a usertoken / musixmatchUserToken cookie value above.
                      </span>
                      <div className="flex items-center gap-1.5">
                        {mxmBrowserBusy ? (
                          <button
                            type="button"
                            onClick={() => {
                              void getElectronApi().musixmatchCancelSignIn();
                              setMxmBrowserBusy(false);
                            }}
                            aria-label="Cancel Musixmatch Sign-In"
                            className="rounded border border-[var(--border-strong)] px-2.5 py-1 text-[11px] text-[var(--status-error)] hover:bg-[var(--status-error-soft)]"
                          >
                            Cancel
                          </button>
                        ) : (
                          <button
                            type="button"
                            onClick={() => void handleMxmBrowserSignIn()}
                            aria-label="Musixmatch Browser Sign-In"
                            className="rounded bg-[var(--accent)] px-2.5 py-1 text-[11px] font-semibold text-[var(--text-inverse)] hover:bg-[var(--accent-hover)]"
                          >
                            Browser Sign-In
                          </button>
                        )}
                      </div>
                      <p className="w-full text-[11px] text-[var(--text-secondary)]">
                        If Google OAuth rejects the embedded window (&quot;This browser or app may not
                        be secure&quot;), sign in with email/password inside the window or paste the
                        musixmatchUserToken cookie from your desktop browser.
                      </p>
                    </div>
                  )}

                  {field.key === 'neteaseCookie' && (
                    <div className="flex flex-wrap items-center justify-between gap-2 border-t border-[var(--border-subtle)] pt-2">
                      <span className="text-[11px] text-[var(--text-secondary)]">
                        Sign in via browser (960x720) using QR, phone, or password to capture HttpOnly MUSIC_U.
                      </span>
                      <div className="flex items-center gap-1.5">
                        {neteaseBusy ? (
                          <button
                            type="button"
                            onClick={() => {
                              void getElectronApi().neteaseCancelSignIn();
                              setNeteaseBusy(false);
                            }}
                            aria-label="Cancel NetEase Sign-In"
                            className="rounded border border-[var(--border-strong)] px-2.5 py-1 text-[11px] text-[var(--status-error)] hover:bg-[var(--status-error-soft)]"
                          >
                            Cancel
                          </button>
                        ) : (
                          <button
                            type="button"
                            onClick={() => void handleNeteaseSignIn()}
                            aria-label="NetEase Browser Sign-In"
                            className="rounded bg-[var(--accent)] px-2.5 py-1 text-[11px] font-semibold text-[var(--text-inverse)] hover:bg-[var(--accent-hover)]"
                          >
                            Browser Sign-In
                          </button>
                        )}
                        {configured && (
                          <button
                            type="button"
                            onClick={() => {
                              void getElectronApi()
                                .neteaseSignOut()
                                .then((updated) => {
                                  setSettingsSnapshot(updated);
                                  addToast('info', 'Signed out of NetEase Cloud Music');
                                })
                                .catch((err) => {
                                  addToast(
                                    'error',
                                    'NetEase sign-out failed',
                                    err instanceof Error ? err.message : String(err),
                                  );
                                });
                            }}
                            aria-label="Sign Out NetEase"
                            className="rounded border border-[var(--border-strong)] px-2.5 py-1 text-[11px] text-[var(--status-error)] hover:bg-[var(--status-error-soft)]"
                          >
                            Sign Out
                          </button>
                        )}
                      </div>
                    </div>
                  )}
                </div>
              );
            })}
          </div>
        </SettingsSection>

        <SettingsSection
          id="ai"
          icon={Sparkles}
          title="AI translation & romanization"
          summary={`${settings.aiConfig.model} · ${settings.aiConfig.targetLanguage}`}
          open={sections.open.ai}
          onToggle={() => sections.toggle('ai')}
        >
          <div className="grid gap-3 sm:grid-cols-3 text-xs">
            <label className="space-y-1">
              <span className="text-[var(--text-secondary)]">OpenAI-Compatible Base URL</span>
              <input
                type="url"
                value={aiBaseUrl}
                onChange={(e) => setAiBaseUrl(e.target.value)}
                aria-label="AI Base URL"
                className="w-full rounded-md border border-[var(--border-subtle)] bg-[var(--bg-input)] px-2.5 py-1.5 font-mono text-[var(--text-primary)] focus:border-[var(--border-focus)] focus:outline-none"
              />
            </label>
            <label className="space-y-1">
              <span className="text-[var(--text-secondary)]">Model</span>
              <input
                type="text"
                value={aiModel}
                onChange={(e) => setAiModel(e.target.value)}
                aria-label="AI Model"
                className="w-full rounded-md border border-[var(--border-subtle)] bg-[var(--bg-input)] px-2.5 py-1.5 font-mono text-[var(--text-primary)] focus:border-[var(--border-focus)] focus:outline-none"
              />
            </label>
            <label className="space-y-1">
              <span className="text-[var(--text-secondary)]">Default Target Language</span>
              <input
                type="text"
                value={aiLang}
                onChange={(e) => setAiLang(e.target.value)}
                aria-label="AI Target Language"
                className="w-full rounded-md border border-[var(--border-subtle)] bg-[var(--bg-input)] px-2.5 py-1.5 text-[var(--text-primary)] focus:border-[var(--border-focus)] focus:outline-none"
              />
            </label>
          </div>

          <div className="flex justify-end">
            <button
              type="button"
              onClick={() => void handleSaveAiConfig()}
              className="inline-flex items-center gap-1.5 rounded-md bg-[var(--accent)] px-3 py-1.5 text-xs font-semibold text-[var(--text-inverse)] hover:bg-[var(--accent-hover)]"
            >
              <Save className="h-3.5 w-3.5" aria-hidden="true" />
              <span>Save AI Settings</span>
            </button>
          </div>
        </SettingsSection>
      </div>

      <ConfirmDialog
        open={confirmReset}
        title="Reset Settings to Defaults"
        message="Reset provider priorities, tagging options, Look customization, and AI endpoint settings to defaults? Encrypted API keys are cleared only if explicitly deleted."
        confirmLabel="Reset Settings"
        danger
        onConfirm={() => void handleResetDefaults()}
        onCancel={() => setConfirmReset(false)}
      />
    </section>
  );
}
