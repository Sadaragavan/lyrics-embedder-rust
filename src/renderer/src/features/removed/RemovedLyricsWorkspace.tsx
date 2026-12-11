import { useEffect, useMemo, useState } from 'react';
import { RefreshCw, RotateCcw, Search } from 'lucide-react';
import type { RemovedLyricRecord } from '../../../../shared/types';
import { getElectronApi } from '../../services/electronBridge';
import { addToast } from '../../stores/uiStore';
import { ConfirmDialog } from '../dialogs/ConfirmDialog';

/** Workspace listing blacklisted lyric candidate fingerprints with filter and restore actions. */
export function RemovedLyricsWorkspace() {
  const [records, setRecords] = useState<RemovedLyricRecord[]>([]);
  const [loading, setLoading] = useState(true);
  const [filterText, setFilterText] = useState('');
  const [confirmRestoreAll, setConfirmRestoreAll] = useState(false);

  const loadRecords = async (): Promise<void> => {
    setLoading(true);
    try {
      const list = await getElectronApi().listRemovedLyrics();
      setRecords(list);
    } catch (err) {
      addToast(
        'error',
        'Failed to load removed lyrics',
        err instanceof Error ? err.message : String(err),
      );
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => {
    void loadRecords();
  }, []);

  const filtered = useMemo(() => {
    const q = filterText.trim().toLowerCase();
    if (!q) return records;
    return records.filter(
      (r) =>
        r.title.toLowerCase().includes(q) ||
        r.artist.toLowerCase().includes(q) ||
        r.provider.toLowerCase().includes(q) ||
        r.snippetLines.some((l) => l.toLowerCase().includes(q)),
    );
  }, [records, filterText]);

  const handleRestoreOne = async (fingerprint: string): Promise<void> => {
    const updated = await getElectronApi().restoreRemovedLyrics([fingerprint]);
    setRecords(updated);
    addToast('success', 'Restored candidate fingerprint');
  };

  const handleRestoreAll = async (): Promise<void> => {
    setConfirmRestoreAll(false);
    const updated = await getElectronApi().restoreAllRemovedLyrics();
    setRecords(updated);
    addToast('success', 'Restored all removed candidates');
  };

  return (
    <section
      aria-label="Removed Lyrics"
      data-testid="workspace-removed"
      className="flex h-full flex-col overflow-hidden bg-[var(--bg-app)]"
    >
      <div className="space-y-3 border-b border-[var(--border-subtle)] bg-[var(--bg-surface)] px-5 py-3.5">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div>
            <h1 className="text-sm font-semibold text-[var(--text-primary)]">
              Removed Lyrics Blacklist ({records.length})
            </h1>
            <p className="text-xs text-[var(--text-secondary)]">
              Fingerprinted candidates hidden from interactive Discover results and skipped in Batch
              auto-matching.
            </p>
          </div>

          <div className="flex items-center gap-2">
            <button
              type="button"
              onClick={() => void loadRecords()}
              aria-label="Refresh removed lyrics"
              className="rounded-md border border-[var(--border-strong)] bg-[var(--bg-elevated)] p-1.5 text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
            >
              <RefreshCw className={`h-3.5 w-3.5 ${loading ? 'animate-spin' : ''}`} aria-hidden="true" />
            </button>

            <button
              type="button"
              disabled={records.length === 0}
              onClick={() => setConfirmRestoreAll(true)}
              data-testid="removed-restore-all-btn"
              className="inline-flex items-center gap-1.5 rounded-md bg-[var(--accent-soft)] px-3 py-1.5 text-xs font-semibold text-[var(--accent)] hover:bg-[var(--accent)] hover:text-[var(--text-inverse)] disabled:opacity-40"
            >
              <RotateCcw className="h-3.5 w-3.5" aria-hidden="true" />
              <span>Restore All</span>
            </button>
          </div>
        </div>

        <div className="relative max-w-sm">
          <Search
            className="pointer-events-none absolute left-2.5 top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-[var(--text-muted)]"
            aria-hidden="true"
          />
          <input
            type="text"
            value={filterText}
            onChange={(e) => setFilterText(e.target.value)}
            placeholder="Filter by title, artist, provider, or snippet..."
            aria-label="Filter removed lyrics"
            className="w-full rounded-md border border-[var(--border-subtle)] bg-[var(--bg-input)] py-1.5 pl-8 pr-2.5 text-xs text-[var(--text-primary)] placeholder:text-[var(--text-muted)] focus:border-[var(--border-focus)] focus:outline-none"
          />
        </div>
      </div>

      <div className="flex-1 overflow-y-auto p-4 space-y-2">
        {loading ? (
          <div className="flex h-40 items-center justify-center text-xs text-[var(--text-muted)]">
            Loading removed candidates...
          </div>
        ) : filtered.length === 0 ? (
          <div className="flex h-40 items-center justify-center rounded-xl border border-dashed border-[var(--border-subtle)] text-xs text-[var(--text-muted)]">
            {records.length === 0
              ? 'No removed lyric candidates in the blacklist.'
              : 'No removed entries match your filter.'}
          </div>
        ) : (
          filtered.map((rec) => (
            <div
              key={rec.fingerprint}
              data-testid={`removed-item-${rec.fingerprint}`}
              className="flex flex-wrap items-start justify-between gap-3 rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-surface)] p-3 text-xs"
            >
              <div className="min-w-0 flex-1 space-y-1.5">
                <div className="flex flex-wrap items-center gap-1.5">
                  <span className="font-semibold text-[var(--text-primary)]">
                    {rec.title || 'Untitled'}
                  </span>
                  <span className="text-[var(--text-secondary)]">— {rec.artist || 'Unknown'}</span>
                  <span className="rounded bg-[var(--accent-soft)] px-1.5 py-0.5 text-[10px] font-medium text-[var(--accent)]">
                    {rec.provider}
                  </span>
                  <span className="rounded bg-[var(--bg-elevated)] px-1.5 py-0.5 font-mono text-[10px] uppercase text-[var(--text-secondary)]">
                    {rec.lyricType} · {rec.lineCount} lines
                  </span>
                </div>

                {rec.snippetLines.length > 0 && (
                  <pre className="rounded bg-[var(--bg-input)] px-2.5 py-1.5 font-mono text-[11px] text-[var(--text-secondary)] whitespace-pre-wrap">
                    {rec.snippetLines.join('\n')}
                  </pre>
                )}

                <div className="font-mono text-[10px] text-[var(--text-muted)]">
                  Fingerprint: {rec.fingerprint.slice(0, 16)}... · Removed{' '}
                  {new Date(rec.removedAt).toLocaleString()}
                </div>
              </div>

              <button
                type="button"
                onClick={() => void handleRestoreOne(rec.fingerprint)}
                aria-label={`Restore ${rec.title || rec.fingerprint}`}
                className="inline-flex shrink-0 items-center gap-1 rounded-md border border-[var(--border-strong)] bg-[var(--bg-elevated)] px-2.5 py-1.5 text-xs font-medium text-[var(--text-primary)] hover:border-[var(--accent)] hover:text-[var(--accent)]"
              >
                <RotateCcw className="h-3.5 w-3.5" aria-hidden="true" />
                <span>Restore</span>
              </button>
            </div>
          ))
        )}
      </div>

      <ConfirmDialog
        open={confirmRestoreAll}
        title="Restore All Removed Lyrics"
        message={`Restore all ${records.length} removed lyric fingerprint(s) so providers can suggest them again?`}
        confirmLabel="Restore All"
        onConfirm={() => void handleRestoreAll()}
        onCancel={() => setConfirmRestoreAll(false)}
      />
    </section>
  );
}
