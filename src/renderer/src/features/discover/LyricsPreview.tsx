import { useMemo } from 'react';

const TOKEN_RE =
  /(\[\d{1,3}:\d{2}(?:[.:]\d{1,3})?\]|<\d{1,3}:\d{2}(?:[.:]\d{1,3})?>)/g;
const META_LINE_RE = /^\s*\[[a-zA-Z#][^\]]*:[^\]]*\]\s*$/;

const LINE_TIME_CLASS = 'text-[var(--badge-synced)]';
const WORD_TIME_CLASS = 'text-[10px] text-[var(--badge-word)] opacity-80';

function LegendKey({ swatch, label }: { swatch: string; label: string }) {
  return (
    <span className="inline-flex items-center gap-1">
      <span className={`h-2 w-2 rounded-sm ${swatch}`} aria-hidden="true" />
      <span>{label}</span>
    </span>
  );
}

/** Raw lyrics with line times, word times and the words themselves told apart by colour. */
export function LyricsPreview({ raw }: { raw: string }) {
  const lines = useMemo(
    () =>
      raw.split('\n').map((line) => ({
        meta: META_LINE_RE.test(line),
        // Splitting on a capturing pattern leaves the timestamps at the odd positions.
        parts: line.split(TOKEN_RE),
      })),
    [raw],
  );
  const hasLineTimes = lines.some((l) => l.parts.some((p, i) => i % 2 === 1 && p[0] === '['));
  const hasWordTimes = lines.some((l) => l.parts.some((p, i) => i % 2 === 1 && p[0] === '<'));

  return (
    <>
      <div
        aria-label="Colour key"
        className="flex flex-wrap items-center gap-3 border-b border-[var(--border-subtle)] px-4 py-1.5 text-[10px] text-[var(--text-secondary)]"
      >
        {hasLineTimes && <LegendKey swatch="bg-[var(--badge-synced)]" label="Line timing" />}
        {hasWordTimes && <LegendKey swatch="bg-[var(--badge-word)]" label="Word timing" />}
        <LegendKey swatch="bg-[var(--text-primary)]" label="Lyrics" />
      </div>
      <pre
        data-testid="lyrics-preview"
        className="flex-1 overflow-auto whitespace-pre-wrap p-4 font-mono text-xs leading-6 text-[var(--text-primary)]"
      >
        {lines.map((line, index) => (
          <span key={index} className={line.meta ? 'text-[var(--text-muted)]' : undefined}>
            {line.parts.map((part, i) =>
              i % 2 === 0 ? (
                part
              ) : (
                <span key={i} className={part[0] === '[' ? LINE_TIME_CLASS : WORD_TIME_CLASS}>
                  {part}
                </span>
              ),
            )}
            {index < lines.length - 1 ? '\n' : ''}
          </span>
        ))}
      </pre>
    </>
  );
}
