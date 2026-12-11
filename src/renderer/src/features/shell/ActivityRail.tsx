import {
  Ban,
  Layers,
  Monitor,
  Moon,
  Music2,
  Settings,
  Sun,
  UserCheck,
  UserX,
} from 'lucide-react';
import { useStore } from '../../stores/createStore';
import { libraryStore } from '../../stores/libraryStore';
import {
  cycleThemePreference,
  setActivityTab,
  setYtmPromptOpen,
  uiStore,
  type ActivityTab,
} from '../../stores/uiStore';

interface NavEntry {
  id: ActivityTab;
  label: string;
  Icon: typeof Music2;
}

const NAV_ITEMS: readonly NavEntry[] = [
  { id: 'studio', label: 'Studio', Icon: Music2 },
  { id: 'batch', label: 'Batch', Icon: Layers },
  { id: 'removed', label: 'Removed', Icon: Ban },
  { id: 'settings', label: 'Settings', Icon: Settings },
];

/** Narrow vertical activity rail switching primary application workspaces and quick utilities. */
export function ActivityRail() {
  const activeTab = useStore(uiStore, (s) => s.activityTab);
  const theme = useStore(uiStore, (s) => s.settings.theme);
  const hasYtmCookies = useStore(uiStore, (s) => s.settings.hasYtMusicCookies);
  const checkedCount = useStore(libraryStore, (s) => s.checkedTrackIds.size);

  const ThemeIcon = theme === 'light' ? Sun : theme === 'dark' ? Moon : Monitor;

  return (
    <aside
      aria-label="Primary Navigation"
      className="flex w-[54px] shrink-0 flex-col items-center justify-between border-r border-[var(--border-subtle)] bg-[var(--bg-surface)] py-3 select-none"
      data-testid="activity-rail"
    >
      <nav className="flex flex-col items-center gap-2">
        {NAV_ITEMS.map(({ id, label, Icon }) => {
          const active = activeTab === id;
          return (
            <button
              key={id}
              type="button"
              onClick={() => setActivityTab(id)}
              aria-label={label}
              aria-current={active ? 'page' : undefined}
              title={label}
              className={`relative flex h-10 w-10 items-center justify-center rounded-lg transition focus-visible:outline-2 focus-visible:outline-[var(--border-focus)] ${
                active
                  ? 'bg-[var(--accent-soft)] text-[var(--accent)]'
                  : 'text-[var(--text-secondary)] hover:bg-[var(--bg-hover)] hover:text-[var(--text-primary)]'
              }`}
            >
              {active && (
                <span
                  aria-hidden="true"
                  className="absolute left-0 top-2 bottom-2 w-0.5 rounded-r bg-[var(--accent)]"
                />
              )}
              <Icon className="h-5 w-5" aria-hidden="true" />
              {id === 'batch' && checkedCount > 0 && (
                <span
                  className="absolute -right-1 -top-1 flex h-4 min-w-4 items-center justify-center rounded-full bg-[var(--accent)] px-1 text-[10px] font-bold text-[var(--text-inverse)]"
                  data-testid="batch-badge-count"
                >
                  {checkedCount}
                </span>
              )}
            </button>
          );
        })}
      </nav>

      <div className="flex flex-col items-center gap-2">
        <button
          type="button"
          onClick={() => {
            if (hasYtmCookies) {
              setActivityTab('settings');
            } else {
              setYtmPromptOpen(true);
            }
          }}
          aria-label={hasYtmCookies ? 'YouTube Music Connected' : 'YouTube Music Not Signed In'}
          title={
            hasYtmCookies
              ? 'YouTube Music session connected'
              : 'Sign in to YouTube Music for private/regional matches'
          }
          className={`flex h-9 w-9 items-center justify-center rounded-lg border border-transparent transition hover:bg-[var(--bg-hover)] focus-visible:outline-2 focus-visible:outline-[var(--border-focus)] ${
            hasYtmCookies ? 'text-[var(--status-ok)]' : 'text-[var(--text-muted)]'
          }`}
        >
          {hasYtmCookies ? (
            <UserCheck className="h-4 w-4" aria-hidden="true" />
          ) : (
            <UserX className="h-4 w-4" aria-hidden="true" />
          )}
        </button>

        <button
          type="button"
          onClick={() => void cycleThemePreference()}
          aria-label={`Theme: ${theme}`}
          title={`Theme: ${theme} (click to cycle)`}
          className="flex h-9 w-9 items-center justify-center rounded-lg text-[var(--text-secondary)] transition hover:bg-[var(--bg-hover)] hover:text-[var(--text-primary)] focus-visible:outline-2 focus-visible:outline-[var(--border-focus)]"
        >
          <ThemeIcon className="h-4 w-4" aria-hidden="true" />
        </button>
      </div>
    </aside>
  );
}
