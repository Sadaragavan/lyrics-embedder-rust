import { useMemo } from 'react';
import { parseWordSegments } from '../../../../shared/lyrics';

export interface WordSegmentTextProps {
  text: string;
  isLineActive: boolean;
  currentTimeMs: number;
}

/**
 * Renders a lyric line's word-by-word tokens (`<mm:ss.xx>word`), marking sung words
 * with `.stage-word-sung` (`translateY(-0.07em)` + accent afterglow, disabled under reduced motion).
 */
export function WordSegmentText({
  text,
  isLineActive,
  currentTimeMs,
}: WordSegmentTextProps) {
  const segments = useMemo(() => parseWordSegments(text), [text]);
  const hasAnyWordTiming = segments.some((s) => s.startMs !== null);

  if (!hasAnyWordTiming) {
    return <span>{text}</span>;
  }

  return (
    <span>
      {segments.map((seg, idx) => {
        const isSung =
          isLineActive &&
          seg.startMs !== null &&
          currentTimeMs >= seg.startMs;

        return (
          <span
            key={idx}
            data-word-sung={isSung ? 'true' : 'false'}
            className={isSung ? 'stage-word-sung whitespace-pre-wrap' : 'whitespace-pre-wrap'}
          >
            {seg.text}
          </span>
        );
      })}
    </span>
  );
}
