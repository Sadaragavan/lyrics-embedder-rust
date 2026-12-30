import { useState } from 'react';
import { RefreshCw, Sparkles, X } from 'lucide-react';
import {
  buildAiTransformInputLines,
  formatLrcTimestamp,
} from '../../../../shared/lyrics';
import type { AiTransformMode, TrackInfo } from '../../../../shared/types';
import { getElectronApi } from '../../services/electronBridge';
import { useStore } from '../../stores/createStore';
import {
  openAlignmentWorkbench,
  useTrackEditorSession,
} from '../../stores/editorStore';
import {
  addToast,
  setActiveDrawer,
  setActivityTab,
  uiStore,
} from '../../stores/uiStore';

export interface AiAssistantDrawerProps {
  track: TrackInfo;
}

/** Right drawer for AI lyric translation & romanization routed cleanly through the Alignment Workbench. */
export function AiAssistantDrawer({ track }: AiAssistantDrawerProps) {
  const activeDrawer = useStore(uiStore, (s) => s.activeDrawer);
  const settings = useStore(uiStore, (s) => s.settings);
  const session = useTrackEditorSession(track);

  const [mode, setMode] = useState<AiTransformMode>('translate');
  const [targetLanguage, setTargetLanguage] = useState<string>(
    settings.aiConfig.targetLanguage || 'English',
  );
  const [loading, setLoading] = useState(false);
  const [preview, setPreview] = useState<{
    trackId: string;
    raw: string;
    mode: AiTransformMode;
    language: string;
  } | null>(null);
  const [errorMsg, setErrorMsg] = useState<string>('');

  if (activeDrawer !== 'ai') {
    return null;
  }

  const inputLines = buildAiTransformInputLines(session.document);
  const trackPreview = preview?.trackId === track.id ? preview : null;

  const handleGenerate = async (): Promise<void> => {
    if (inputLines.length === 0) return;
    setLoading(true);
    setPreview(null);
    setErrorMsg('');
    const language = targetLanguage.trim() || 'English';
    try {
      const res = await getElectronApi().aiTransformLyrics({
        trackId: track.id,
        mode,
        targetLanguage: mode === 'translate' ? language : undefined,
        lines: inputLines,
      });

      const timedMap = new Map<number, number | null>();
      session.document.lines.forEach((l, idx) => {
        timedMap.set(idx, l.timeMs);
      });

      const outLines = res.lines.map((item) => {
        const ms = timedMap.get(item.index) ?? null;
        return ms !== null ? `${formatLrcTimestamp(ms)}${item.output}` : item.output;
      });
      setPreview({ trackId: track.id, raw: outLines.join('\n'), mode, language });
    } catch (err) {
      const msg = err instanceof Error ? err.message : String(err);
      setErrorMsg(msg);
      addToast('error', 'AI transform failed', msg);
    } finally {
      setLoading(false);
    }
  };

  const handleOpenInWorkbench = (): void => {
    if (!trackPreview?.raw.trim()) return;
    openAlignmentWorkbench({
      trackId: track.id,
      targetRole: trackPreview.mode === 'romanize' ? 'romanization' : 'translation',
      incomingRaw: trackPreview.raw,
      incomingLabel: `AI ${trackPreview.mode === 'romanize' ? 'Romanization' : `Translation (${trackPreview.language})`}`,
      returnToDiscover: false,
    });
  };

  return (
    <aside
      aria-label="AI Lyrics Assistant"
      data-testid="ai-assistant-drawer"
      className="flex w-80 shrink-0 flex-col border-l border-[var(--border-subtle)] bg-[var(--bg-surface)]"
    >
      <div className="flex items-center justify-between border-b border-[var(--border-subtle)] px-4 py-3">
        <div className="flex items-center gap-2 text-xs font-semibold text-[var(--text-primary)]">
          <Sparkles className="h-4 w-4 text-[var(--accent)]" aria-hidden="true" />
          <span>AI Layer Generator</span>
        </div>
        <button
          type="button"
          onClick={() => setActiveDrawer('none')}
          aria-label="Close AI drawer"
          className="rounded p-1 text-[var(--text-muted)] hover:bg-[var(--bg-hover)] hover:text-[var(--text-primary)]"
        >
          <X className="h-3.5 w-3.5" aria-hidden="true" />
        </button>
      </div>

      <div className="flex-1 space-y-3 overflow-y-auto p-4 text-xs">
        {!settings.hasAiApiKey && (
          <div className="rounded-lg bg-[var(--status-warn-soft)] p-2.5 text-[var(--status-warn)]">
            <p className="font-medium">No AI API key configured.</p>
            <button
              type="button"
              onClick={() => {
                setActiveDrawer('none');
                setActivityTab('settings');
              }}
              className="mt-1 underline"
            >
              Configure in Settings
            </button>
          </div>
        )}

        <div className="grid grid-cols-2 gap-1 rounded-lg bg-[var(--bg-elevated)] p-0.5">
          {(['translate', 'romanize'] as const).map((m) => (
            <button
              key={m}
              type="button"
              onClick={() => setMode(m)}
              className={`rounded-md py-1.5 text-xs font-medium capitalize transition ${
                mode === m
                  ? 'bg-[var(--accent-soft)] text-[var(--accent)]'
                  : 'text-[var(--text-secondary)] hover:text-[var(--text-primary)]'
              }`}
            >
              {m}
            </button>
          ))}
        </div>

        {mode === 'translate' && (
          <label className="block space-y-1">
            <span className="text-[var(--text-secondary)]">Target Language</span>
            <input
              type="text"
              value={targetLanguage}
              onChange={(e) => setTargetLanguage(e.target.value)}
              className="w-full rounded-md border border-[var(--border-subtle)] bg-[var(--bg-input)] px-2.5 py-1.5 text-xs text-[var(--text-primary)] focus:border-[var(--border-focus)] focus:outline-none"
            />
          </label>
        )}

        <button
          type="button"
          disabled={loading || inputLines.length === 0 || !settings.hasAiApiKey}
          onClick={() => void handleGenerate()}
          data-testid="ai-generate-btn"
          className="flex w-full items-center justify-center gap-1.5 rounded-md bg-[var(--accent)] py-2 text-xs font-semibold text-[var(--text-inverse)] hover:bg-[var(--accent-hover)] disabled:opacity-45"
        >
          {loading ? (
            <RefreshCw className="h-3.5 w-3.5 animate-spin" aria-hidden="true" />
          ) : (
            <Sparkles className="h-3.5 w-3.5" aria-hidden="true" />
          )}
          <span>{loading ? 'Generating...' : `Generate (${inputLines.length} lines)`}</span>
        </button>

        {errorMsg && (
          <div className="rounded-lg bg-[var(--status-error-soft)] p-2.5 text-[11px] text-[var(--status-error)]">
            {errorMsg}
          </div>
        )}

        {trackPreview?.raw && (
          <div className="space-y-2">
            <div className="text-[11px] font-semibold uppercase tracking-wide text-[var(--text-secondary)]">
              Preview Output
            </div>
            <pre className="max-h-60 overflow-auto rounded-lg border border-[var(--border-subtle)] bg-[var(--bg-input)] p-2.5 font-mono text-[11px] text-[var(--text-primary)] whitespace-pre-wrap">
              {trackPreview.raw}
            </pre>
            <button
              type="button"
              onClick={handleOpenInWorkbench}
              data-testid="ai-open-workbench-btn"
              className="w-full rounded-md bg-[var(--accent-soft)] py-2 text-xs font-semibold text-[var(--accent)] hover:bg-[var(--accent)] hover:text-[var(--text-inverse)]"
            >
              Review in Alignment Workbench...
            </button>
          </div>
        )}
      </div>
    </aside>
  );
}
