import { describe, expect, it } from 'vitest';
import {
  buildEvaluatedCandidate,
  buildProviderPriorityMap,
  deduplicateAndSortCandidates,
  normalizeMatchText,
  stripLatinDiacritics,
} from '../../src/shared/matching';
import type { ProviderSearchQuery } from '../../src/shared/types';

describe('matching & text normalization', () => {
  it('strips consecutive multi-diacritic Latin combining marks without stateful regex skips while keeping Japanese dakuten', () => {
    // Vietnamese stacked diacritics: ệ (e + circumflex + dot below), ấ (a + circumflex + acute)
    expect(stripLatinDiacritics('Tiếng Việt ệ ấ ộ')).toBe('Tieng Viet e a o');
    // Japanese dakuten/handakuten must be preserved
    expect(stripLatinDiacritics('がぎぐげご パピプペポ Café')).toBe('がぎぐげご パピプペポ Cafe');
    expect(normalizeMatchText('Tiếng Việt (Official Video)')).toBe('tieng viet');
  });

  it('ranks candidates by likelyMatch, lyricType, closest length (<=1s exact, unknown last), and provider priority', () => {
    const query: ProviderSearchQuery = {
      title: 'Starlight',
      artist: 'Muse',
      durationSec: 240,
    };

    const priorityMap = buildProviderPriorityMap([
      { id: 'netease', enabled: true, priority: 2 },
      { id: 'lrclib', enabled: true, priority: 1 },
      { id: 'qqmusic', enabled: false, priority: 0 },
    ]);
    expect(priorityMap.get('lrclib')).toBe(0);
    expect(priorityMap.get('netease')).toBe(1);
    expect(priorityMap.has('qqmusic')).toBe(false);

    const unknownDur = buildEvaluatedCandidate(
      {
        id: '1',
        provider: 'netease',
        title: 'Starlight',
        artist: 'Muse',
        durationSec: null,
        rawLyrics: '[00:10.00]<00:10.00>Word',
      },
      query,
    );
    const farDur = buildEvaluatedCandidate(
      {
        id: '2',
        provider: 'netease',
        title: 'Starlight',
        artist: 'Muse',
        durationSec: 244,
        rawLyrics: '[00:10.00]<00:10.00>Word2',
      },
      query,
    );
    const exactDur = buildEvaluatedCandidate(
      {
        id: '3',
        provider: 'lrclib',
        title: 'Starlight',
        artist: 'Muse',
        durationSec: 241, // <= 1s difference treated as exact
        rawLyrics: '[00:10.00]<00:10.00>Word3',
      },
      query,
    );

    const sorted = deduplicateAndSortCandidates([unknownDur, farDur, exactDur], priorityMap);
    expect(sorted.map((c) => c.id)).toEqual(['3', '2', '1']);
  });

  it('flags version and part-number mismatches in checkReasons', () => {
    const cand = buildEvaluatedCandidate(
      {
        id: 'remix',
        provider: 'lrclib',
        title: 'Song (Live Remix) Part II',
        artist: 'Artist',
        durationSec: 200,
        rawLyrics: '[00:10.00]Line',
      },
      { title: 'Song Part 1', artist: 'Artist', durationSec: 200 },
    );
    expect(cand.likelyMatch).toBe(false);
    expect(cand.versionMismatch).toContain('live');
    expect(cand.partNumberMismatch).toContain('part 2 vs 1');
  });

  it('merges duplicate lyric candidates while never collapsing distinct YouTube Music video matches', () => {
    const query: ProviderSearchQuery = { title: 'Song', artist: 'Artist', durationSec: 200 };

    const dupA = buildEvaluatedCandidate(
      {
        id: 'a',
        provider: 'lrclib',
        title: 'Song',
        artist: 'Artist',
        durationSec: 200,
        rawLyrics: '[00:10.00]Hello',
        attribution: { displayName: 'Unison Submit' },
      },
      query,
    );
    const dupB = buildEvaluatedCandidate(
      {
        id: 'b',
        provider: 'netease',
        title: 'Song',
        artist: 'Artist',
        durationSec: 200,
        rawLyrics: '[00:10.00]Hello',
      },
      query,
    );

    const ytm1 = buildEvaluatedCandidate(
      {
        id: 'ytm-1',
        provider: 'ytmusic-search',
        title: 'Song',
        artist: 'Artist',
        durationSec: 200,
        rawLyrics: '',
        videoId: 'vid00000001',
      },
      query,
    );
    const ytm2 = buildEvaluatedCandidate(
      {
        id: 'ytm-2',
        provider: 'ytmusic-search',
        title: 'Song',
        artist: 'Artist',
        durationSec: 201,
        rawLyrics: '',
        videoId: 'vid00000002',
      },
      query,
    );

    const out = deduplicateAndSortCandidates([dupA, dupB, ytm1, ytm2]);
    expect(out).toHaveLength(3);
    const mergedLyric = out.find((c) => c.rawLyrics === '[00:10.00]Hello');
    expect(mergedLyric?.sources).toEqual(['lrclib', 'netease']);
    expect(mergedLyric?.attribution?.displayName).toBe('Unison Submit');

    const ytmResults = out.filter((c) => c.provider === 'ytmusic-search');
    expect(ytmResults.map((c) => c.videoId)).toEqual(['vid00000001', 'vid00000002']);
  });
});
