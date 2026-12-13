import { describe, expect, it } from 'vitest';
import {
  applyCandidateFilters,
  DEFAULT_CANDIDATE_FILTERS,
  type CandidateFilters,
} from '../../src/renderer/src/features/discover/candidateFilters';
import { parseLyrics } from '../../src/shared/lyrics';
import type { ProviderSearchCandidate } from '../../src/shared/types';

function cand(id: string, overrides: Partial<ProviderSearchCandidate>): ProviderSearchCandidate {
  return {
    id,
    provider: 'lrclib',
    title: 'T',
    artist: 'A',
    album: '',
    durationSec: 200,
    lyricType: 'synced',
    rawLyrics: '',
    document: parseLyrics(''),
    hasTranslation: false,
    hasRomanization: false,
    instrumental: false,
    likelyMatch: true,
    checkReasons: [],
    sources: ['lrclib'],
    durationDiffSec: 0,
    titleSimilarity: 1,
    artistSimilarity: 1,
    ...overrides,
  };
}

const POOL: ProviderSearchCandidate[] = [
  cand('word', { lyricType: 'word', hasTranslation: true }),
  cand('synced', { hasRomanization: true, likelyMatch: false }),
  cand('plain', { lyricType: 'plain', provider: 'kugou', sources: ['kugou'] }),
  cand('empty', { lyricType: 'empty', provider: 'netease', sources: ['netease', 'kugou'] }),
];

function ids(patch: Partial<CandidateFilters>): string[] {
  return applyCandidateFilters(POOL, { ...DEFAULT_CANDIDATE_FILTERS, ...patch }).map((c) => c.id);
}

describe('applyCandidateFilters', () => {
  it('keeps everything, in order, with the default filters', () => {
    expect(ids({})).toEqual(['word', 'synced', 'plain', 'empty']);
  });

  it('filters to likely matches', () => {
    expect(ids({ likelyOnly: true })).toEqual(['word', 'plain', 'empty']);
  });

  it('applies each minimum lyric type tier', () => {
    expect(ids({ minLyricType: 'synced' })).toEqual(['word', 'synced']);
    expect(ids({ minLyricType: 'word' })).toEqual(['word']);
  });

  it('applies each layer filter', () => {
    expect(ids({ layers: 'translation' })).toEqual(['word']);
    expect(ids({ layers: 'romanization' })).toEqual(['synced']);
  });

  it('matches a provider subset against every source', () => {
    expect(ids({ providers: new Set(['kugou']) })).toEqual(['plain', 'empty']);
  });

  it('combines filters', () => {
    expect(ids({ likelyOnly: true, minLyricType: 'synced', providers: new Set(['lrclib']) })).toEqual(
      ['word'],
    );
  });

  it('handles empty input and never mutates it', () => {
    expect(applyCandidateFilters([], DEFAULT_CANDIDATE_FILTERS)).toEqual([]);
    const snapshot = [...POOL];
    const out = applyCandidateFilters(POOL, DEFAULT_CANDIDATE_FILTERS);
    expect(out).not.toBe(POOL);
    expect(POOL).toEqual(snapshot);
  });
});
