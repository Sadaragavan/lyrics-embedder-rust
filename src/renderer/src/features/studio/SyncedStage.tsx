import { useEffect, useMemo, useRef } from 'react';
import { getEffectiveLineRoles, stripWordTimestamps } from '../../../../shared/lyrics';
import type { TrackInfo } from '../../../../shared/types';
import { audioEngine } from '../../services/audioEngine';
import { useStore } from '../../stores/createStore';
import { useTrackEditorSession } from '../../stores/editorStore';
import { playerStore } from '../../stores/playerStore';
import { setStudioMode, uiStore } from '../../stores/uiStore';
import { LookPopover } from './LookPopover';
import { WordSegmentText } from './WordSegmentText';

export interface SyncedStageProps {
  track: TrackInfo;
}

function findActiveLineIndex(
  lines: ReadonlyArray<{ timeMs: number | null }>,
  currentTimeMs: number,
): number {
  let activeIdx = -1;
  for (let i = 0; i < lines.length; i += 1) {
    const t = lines[i]!.timeMs;
    if (t !== null && t <= currentTimeMs + 120) {
      activeIdx = i;
    }
  }
  return activeIdx;
}

/**
 * Better Lyrics / ytm-rs Stage view:
 * - Left-aligned, bold, line-height 1.333
 * - Inactive lines at opacity 0.3, scale 0.95, subtle blur
 * - Active line anchored at 37% height
 * - Romanization at ~53% and translation at ~67% of primary line size
 * - Musical note glyph (♪) on empty/break lines
 */
export function SyncedStage({ track }: SyncedStageProps) {
  const session = useTrackEditorSession(track);
  const look = useStore(uiStore, (s) => s.settings.playerLook);
  const playerTrackId = useStore(playerStore, (s) => s.activeTrackId);
  const rawTimeMs = useStore(playerStore, (s) => s.currentTimeMs);

  const currentTimeMs = playerTrackId === track.id ? rawTimeMs : 0;
  const lines = session.document.lines;
  const activeIndex = useMemo(
    () => (session.document.type === 'plain' ? -1 : findActiveLineIndex(lines, currentTimeMs)),
    [lines, currentTimeMs, session.document.type],
  );

  const scrollRef = useRef<HTMLDivElement | null>(null);
  const lineRefs = useRef<Array<HTMLButtonElement | null>>([]);

  useEffect(() => {
    if (activeIndex < 0) return;
    const container = scrollRef.current;
    const rowEl = lineRefs.current[activeIndex];
    if (!container || !rowEl) return;

    const anchorPx = container.clientHeight * 0.37;
    const targetTop = Math.max(0, rowEl.offsetTop - anchorPx);
    if (typeof container.scrollTo === 'function') {
      container.scrollTo({
        top: targetTop,
        behavior: look.motionEnabled ? 'smooth' : 'auto',
      });
    } else {
      container.scrollTop = targetTop;
    }
  }, [activeIndex, look.motionEnabled]);

  const primaryPx = Math.round(28 * look.lyricScale);
  const translationPx = Math.round(primaryPx * 0.67 * look.extraScale);
  const romanizationPx = Math.round(primaryPx * 0.53 * look.extraScale);

  return (
    <section
      aria-label="Synced Lyric Stage"
      data-testid="synced-stage"
      data-anchor-percent="37"
      data-roman-ratio="0.53"
      data-trans-ratio="0.67"
      className={`relative flex h-full flex-col overflow-hidden bg-[var(--bg-stage)] ${
        look.motionEnabled ? '' : 'stage-no-motion'
      }`}
    >
      {/* Top-right Look controls */}
      <div className="flex items-center justify-between px-6 pt-3 pb-1">
        <span className="text-[11px] font-medium uppercase tracking-wider text-[var(--text-muted)]">
          Stage Preview
        </span>
        <LookPopover />
      </div>

      {lines.length === 0 ? (
        <div className="flex flex-1 flex-col items-center justify-center gap-3 px-6 text-center">
          <p className="text-sm text-[var(--text-secondary)]">
            This track has no lyrics yet.
          </p>
          <div className="flex items-center gap-2">
            <button
              type="button"
              onClick={() => setStudioMode('discover')}
              className="rounded-lg bg-[var(--accent)] px-3.5 py-1.5 text-xs font-semibold text-[var(--text-inverse)] hover:bg-[var(--accent-hover)]"
            >
              Find Lyrics
            </button>
            <button
              type="button"
              onClick={() => setStudioMode('timeline')}
              className="rounded-lg border border-[var(--border-strong)] px-3.5 py-1.5 text-xs font-medium text-[var(--text-primary)] hover:bg-[var(--bg-hover)]"
            >
              Type in Timeline
            </button>
          </div>
        </div>
      ) : (
        <div
          ref={scrollRef}
          className="flex-1 overflow-y-auto px-8 sm:px-14"
          style={{ paddingTop: '37%', paddingBottom: '55%' }}
        >
          <div className="flex max-w-3xl flex-col items-start gap-6 text-left">
            {lines.map((line, idx) => {
              const isActive = idx === activeIndex;
              const roles = session.lineRoles[idx] ?? getEffectiveLineRoles(line);
              const primaryRaw = line.texts[0] ?? '';
              const isBreak = stripWordTimestamps(primaryRaw) === '';

              const secondaryEntries = line.texts
                .slice(1)
                .map((txt, subIdx) => ({
                  text: txt,
                  role: roles[subIdx + 1] ?? 'extra',
                }))
                .filter((e) => stripWordTimestamps(e.text).length > 0);

              return (
                <button
                  key={`${idx}-${line.timeMs ?? 'plain'}`}
                  ref={(el) => {
                    lineRefs.current[idx] = el;
                  }}
                  type="button"
                  data-stage-line-index={idx}
                  data-stage-active={isActive ? 'true' : 'false'}
                  onClick={() => {
                    if (line.timeMs !== null) {
                      void audioEngine.seekMs(line.timeMs);
                    }
                  }}
                  className={`block w-full text-left font-bold leading-[1.333] transition duration-200 focus-visible:outline-2 focus-visible:outline-[var(--border-focus)] ${
                    isActive
                      ? 'text-[var(--text-primary)] opacity-100'
                      : 'stage-line-inactive text-[var(--text-primary)] hover:opacity-75'
                  }`}
                  style={{ lineHeight: 'var(--stage-line-height)' }}
                >
                  {isBreak ? (
                    <span
                      data-testid="stage-break-note"
                      className="inline-block text-[var(--accent)]"
                      style={{ fontSize: `${primaryPx}px` }}
                      aria-label="Instrumental break"
                    >
                      ♪
                    </span>
                  ) : (
                    <div style={{ fontSize: `${primaryPx}px` }}>
                      <WordSegmentText
                        text={primaryRaw}
                        isLineActive={isActive}
                        currentTimeMs={currentTimeMs}
                      />
                    </div>
                  )}

                  {secondaryEntries.map((entry, subIdx) => {
                    const sizePx =
                      entry.role === 'romanization' ? romanizationPx : translationPx;
                    return (
                      <div
                        key={subIdx}
                        data-stage-layer-role={entry.role}
                        className="mt-1 font-semibold text-[var(--text-secondary)]"
                        style={{ fontSize: `${sizePx}px`, lineHeight: 1.333 }}
                      >
                        {stripWordTimestamps(entry.text)}
                      </div>
                    );
                  })}
                </button>
              );
            })}
          </div>
        </div>
      )}
    </section>
  );
}
