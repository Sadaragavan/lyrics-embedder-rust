import { useRef } from 'react';
import { Crosshair, FileCode2 } from 'lucide-react';
import { formatLrcTimestamp } from '../../../../shared/lyrics';
import type { TrackInfo } from '../../../../shared/types';
import { draftAutosaver } from '../../services/draftAutosaver';
import { useStore } from '../../stores/createStore';
import { updateTrackLyrics, useTrackEditorSession } from '../../stores/editorStore';
import { playerStore } from '../../stores/playerStore';

export interface RawLrcEditorProps {
  track: TrackInfo;
}

/** Monospace raw LRC / Enhanced LRC source editor synced live with `editorStore` and `draftAutosaver`. */
export function RawLrcEditor({ track }: RawLrcEditorProps) {
  const session = useTrackEditorSession(track);
  const playerTrackId = useStore(playerStore, (s) => s.activeTrackId);
  const playerTimeMs = useStore(playerStore, (s) => s.currentTimeMs);
  const textareaRef = useRef<HTMLTextAreaElement | null>(null);

  const currentTimeMs = playerTrackId === track.id ? playerTimeMs : 0;
  const lineCount = session.rawText ? session.rawText.split('\n').length : 0;

  const handleChange = (nextText: string): void => {
    updateTrackLyrics(track, nextText, { pushHistory: true });
    draftAutosaver.scheduleTrackSave(track.id);
  };

  const insertPlayheadTag = (): void => {
    const el = textareaRef.current;
    const tag = formatLrcTimestamp(Math.max(0, Math.round(currentTimeMs)));
    if (!el) {
      handleChange(`${session.rawText}${session.rawText.endsWith('\n') || !session.rawText ? '' : '\n'}${tag}`);
      return;
    }
    const start = el.selectionStart ?? session.rawText.length;
    const end = el.selectionEnd ?? start;
    const next = `${session.rawText.slice(0, start)}${tag}${session.rawText.slice(end)}`;
    handleChange(next);
    requestAnimationFrame(() => {
      el.focus();
      el.setSelectionRange(start + tag.length, start + tag.length);
    });
  };

  return (
    <section
      aria-label="Raw LRC Source Editor"
      data-testid="raw-lrc-editor"
      className="flex h-full flex-col overflow-hidden bg-[var(--bg-app)]"
    >
      <div className="flex items-center justify-between border-b border-[var(--border-subtle)] bg-[var(--bg-surface)] px-4 py-2 text-xs">
        <div className="flex items-center gap-2 text-[var(--text-secondary)]">
          <FileCode2 className="h-3.5 w-3.5 text-[var(--accent)]" aria-hidden="true" />
          <span className="font-semibold text-[var(--text-primary)]">Source LRC</span>
          <span className="rounded bg-[var(--bg-elevated)] px-1.5 py-0.5 text-[10px] font-mono uppercase text-[var(--accent)]">
            {session.document.type}
          </span>
          <span className="text-[11px] font-mono text-[var(--text-muted)]">
            {lineCount} lines
          </span>
        </div>

        <button
          type="button"
          onClick={insertPlayheadTag}
          className="inline-flex items-center gap-1 rounded-md bg-[var(--accent-soft)] px-2.5 py-1 text-xs font-medium text-[var(--accent)] hover:bg-[var(--accent)] hover:text-[var(--text-inverse)]"
        >
          <Crosshair className="h-3.5 w-3.5" aria-hidden="true" />
          <span>Insert {formatLrcTimestamp(currentTimeMs)}</span>
        </button>
      </div>

      <div className="flex min-h-0 flex-1 overflow-hidden p-4">
        <textarea
          ref={textareaRef}
          value={session.rawText}
          onChange={(e) => handleChange(e.target.value)}
          spellCheck={false}
          aria-label="Raw LRC text"
          placeholder="[00:12.34]<00:12.34>Enter <00:12.80>LRC lyrics..."
          className="h-full w-full resize-none rounded-xl border border-[var(--border-subtle)] bg-[var(--bg-input)] p-4 font-mono text-xs leading-6 text-[var(--text-primary)] placeholder:text-[var(--text-muted)] focus:border-[var(--border-focus)] focus:outline-none"
        />
      </div>
    </section>
  );
}
