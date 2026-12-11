import type {
  CandidateLayerColumn,
  LyricDocument,
  LyricLayerRole,
  LyricType,
  ProviderAttribution,
  ProviderId,
  ProviderSearchCandidate,
  ProviderSearchQuery,
} from '../types';
import {
  attachLineRoles,
  getEffectiveLineRoles,
  isMultiLayerDocument,
  parseLyrics,
  serializeLyrics,
} from '../lyrics';
import { computeTextSimilarity, splitArtistCredits } from './text-normalize';
import { detectPartNumberMismatch, detectVersionMismatch } from './version-tags';

export const DEFAULT_DURATION_TOLERANCE_SEC = 5;
const TITLE_MATCH_THRESHOLD = 0.85;
const ARTIST_MATCH_THRESHOLD = 0.7;

export interface MetadataEvaluationResult {
  titleSimilarity: number;
  artistSimilarity: number;
  durationDiffSec: number | null;
  versionMismatch: string | null;
  partNumberMismatch: string | null;
  checkReasons: string[];
  likelyMatch: boolean;
}

/** Computes rounded 1-decimal duration difference in seconds, or `null` if either side is unknown. */
export function computeDurationDiffSec(
  queryDurationSec?: number | null,
  candidateDurationSec?: number | null,
): number | null {
  if (
    !queryDurationSec ||
    !Number.isFinite(queryDurationSec) ||
    queryDurationSec <= 0 ||
    !candidateDurationSec ||
    !Number.isFinite(candidateDurationSec) ||
    candidateDurationSec <= 0
  ) {
    return null;
  }
  return Math.round(Math.abs(queryDurationSec - candidateDurationSec) * 10) / 10;
}

/** Computes best pairwise artist similarity across multi-artist credit strings. */
export function computeBestArtistSimilarity(queryArtist: string, candidateArtist: string): number {
  const qArtists = splitArtistCredits(queryArtist);
  if (qArtists.length === 0) {
    return 1;
  }
  const cArtists = splitArtistCredits(candidateArtist);
  if (cArtists.length === 0) {
    return 0;
  }

  let best = computeTextSimilarity(queryArtist, candidateArtist);
  for (const qa of qArtists) {
    for (const ca of cArtists) {
      const sim = computeTextSimilarity(qa, ca);
      if (sim > best) {
        best = sim;
      }
    }
  }
  return best;
}

/** Evaluates title, artist, duration, version, and part-number agreement between query and candidate. */
export function evaluateMetadataMatch(
  query: Pick<ProviderSearchQuery, 'title' | 'artist' | 'album' | 'durationSec'>,
  candidate: { title: string; artist: string; album?: string; durationSec: number | null },
  durationToleranceSec = DEFAULT_DURATION_TOLERANCE_SEC,
): MetadataEvaluationResult {
  const checkReasons: string[] = [];

  const titleTrimmed = candidate.title.trim();
  const titleSimilarity =
    titleTrimmed.length === 0 ? 0 : computeTextSimilarity(query.title, titleTrimmed);

  if (titleTrimmed.length === 0) {
    checkReasons.push('missing title');
  } else if (titleSimilarity < TITLE_MATCH_THRESHOLD) {
    checkReasons.push('different title');
  }

  const queryArtistTrimmed = query.artist.trim();
  const candArtistTrimmed = candidate.artist.trim();
  let artistSimilarity = 1;
  if (queryArtistTrimmed.length > 0) {
    if (candArtistTrimmed.length === 0) {
      artistSimilarity = 0;
      checkReasons.push('missing artist');
    } else {
      artistSimilarity = computeBestArtistSimilarity(queryArtistTrimmed, candArtistTrimmed);
      if (artistSimilarity < ARTIST_MATCH_THRESHOLD) {
        checkReasons.push('different artist');
      }
    }
  }

  const durationDiffSec = computeDurationDiffSec(query.durationSec, candidate.durationSec);
  if (
    query.durationSec &&
    query.durationSec > 0 &&
    candidate.durationSec !== null &&
    candidate.durationSec > 0 &&
    durationDiffSec !== null &&
    durationDiffSec > durationToleranceSec
  ) {
    const direction = candidate.durationSec > query.durationSec ? 'longer' : 'shorter';
    checkReasons.push(`${durationDiffSec} s ${direction}`);
  } else if (
    query.durationSec &&
    query.durationSec > 0 &&
    (candidate.durationSec === null || candidate.durationSec <= 0)
  ) {
    checkReasons.push('unknown length');
  }

  const qMod = `${query.title} ${query.album ?? ''}`.trim();
  const cMod = `${candidate.title} ${candidate.album ?? ''}`.trim();
  const versionMismatch = detectVersionMismatch(qMod, cMod);
  if (versionMismatch) {
    checkReasons.push(`different version (${versionMismatch})`);
  }

  const partNumberMismatch = detectPartNumberMismatch(qMod, cMod);
  if (partNumberMismatch) {
    checkReasons.push(`different version (${partNumberMismatch})`);
  }

  return {
    titleSimilarity,
    artistSimilarity,
    durationDiffSec,
    versionMismatch,
    partNumberMismatch,
    checkReasons,
    likelyMatch: checkReasons.length === 0,
  };
}

/** Detects out-of-range or collapsed identical timestamps in a synced lyric document. */
export function checkTimestampSanity(
  doc: LyricDocument,
  trackDurationSec?: number | null,
): string[] {
  if (doc.type !== 'synced' && doc.type !== 'word') {
    return [];
  }

  const timed = doc.lines.filter(
    (line): line is typeof line & { timeMs: number } =>
      line.timeMs !== null && Number.isFinite(line.timeMs),
  );
  if (timed.length === 0) {
    return [];
  }

  const issues: string[] = [];
  if (trackDurationSec && Number.isFinite(trackDurationSec) && trackDurationSec > 0) {
    const limitMs = (trackDurationSec + 5) * 1000;
    if (timed.some((line) => line.timeMs > limitMs)) {
      issues.push('timestamps out of range');
    }
  }

  if (timed.length > 1) {
    const distinctTimes = new Set(timed.map((line) => Math.round(line.timeMs)));
    if (distinctTimes.size === 1) {
      issues.push('all timestamps identical');
    }
  }

  return issues;
}

/** Splits a parsed document into layer columns (`primary`, `translation`, `romanization`). */
export function buildCandidateLayersFromDocument(doc: LyricDocument): CandidateLayerColumn[] {
  if (doc.type === 'empty') {
    return [];
  }

  const primaryDocLines: LyricDocument['lines'] = [];
  const translationDocLines: LyricDocument['lines'] = [];
  const romanizationDocLines: LyricDocument['lines'] = [];

  for (const line of doc.lines) {
    const roles = getEffectiveLineRoles(line);
    let primaryText = '';
    let translationText = '';
    let romanizationText = '';

    line.texts.forEach((text, idx) => {
      const role = roles[idx] ?? 'extra';
      if (role === 'primary' && !primaryText) {
        primaryText = text;
      } else if (role === 'translation' && !translationText) {
        translationText = text;
      } else if (role === 'romanization' && !romanizationText) {
        romanizationText = text;
      } else if (!primaryText && role === 'extra') {
        primaryText = text;
      }
    });

    if (primaryText.length > 0 || line.texts.length === 1) {
      primaryDocLines.push({
        timeMs: line.timeMs,
        texts: [primaryText],
        roles: ['primary'],
      });
    }
    if (translationText.length > 0) {
      translationDocLines.push({
        timeMs: line.timeMs,
        texts: [translationText],
        roles: ['primary'],
      });
    }
    if (romanizationText.length > 0) {
      romanizationDocLines.push({
        timeMs: line.timeMs,
        texts: [romanizationText],
        roles: ['primary'],
      });
    }
  }

  const makeColumn = (
    id: string,
    label: string,
    suggestedRole: CandidateLayerColumn['suggestedRole'],
    lines: LyricDocument['lines'],
  ): CandidateLayerColumn | null => {
    if (lines.length === 0) {
      return null;
    }
    const colDoc: LyricDocument = {
      type: doc.type,
      lines,
      metadata: [],
      offsetAppliedMs: 0,
    };
    const rawLyrics = serializeLyrics(colDoc, { keepWordTimestamps: true });
    const parsed = parseLyrics(rawLyrics);
    if (parsed.type === 'empty') {
      return null;
    }
    return {
      id,
      label,
      suggestedRole,
      rawLyrics,
      document: parsed,
    };
  };

  const columns: CandidateLayerColumn[] = [];
  const primaryCol = makeColumn('primary', 'Original', 'primary', primaryDocLines);
  if (primaryCol) {
    columns.push(primaryCol);
  }
  const transCol = makeColumn('translation', 'Translation', 'translation', translationDocLines);
  if (transCol) {
    columns.push(transCol);
  }
  const romaCol = makeColumn('romanization', 'Romanization', 'romanization', romanizationDocLines);
  if (romaCol) {
    columns.push(romaCol);
  }

  return columns;
}

export interface BuildCandidateInput {
  id: string;
  provider: ProviderId;
  title: string;
  artist: string;
  album?: string;
  durationSec: number | null;
  rawLyrics: string;
  parsedDocument?: LyricDocument;
  instrumental?: boolean;
  layers?: CandidateLayerColumn[];
  lineRoles?: LyricLayerRole[][];
  attribution?: ProviderAttribution;
  sourceUrl?: string;
  videoId?: string;
  creditNotes?: string[];
  extraCheckReasons?: string[];
  lyricTypeOverride?: LyricType;
}

/** Builds a fully scored, layer-attached `ProviderSearchCandidate` using a single parse pass. */
export function buildEvaluatedCandidate(
  input: BuildCandidateInput,
  query: ProviderSearchQuery,
  options?: { durationToleranceSec?: number },
): ProviderSearchCandidate {
  const baseDoc = input.parsedDocument ?? parseLyrics(input.rawLyrics);
  const finalDocument = input.lineRoles
    ? attachLineRoles(baseDoc, input.lineRoles)
    : baseDoc;
  const lyricType = input.lyricTypeOverride ?? finalDocument.type;

  const evalResult = evaluateMetadataMatch(
    query,
    {
      title: input.title,
      artist: input.artist,
      album: input.album,
      durationSec: input.durationSec,
    },
    options?.durationToleranceSec ?? DEFAULT_DURATION_TOLERANCE_SEC,
  );

  const timestampSanityIssues = checkTimestampSanity(finalDocument, query.durationSec);
  const checkReasons = [
    ...evalResult.checkReasons,
    ...timestampSanityIssues,
    ...(input.extraCheckReasons ?? []),
  ];

  const layers =
    input.layers && input.layers.length > 0
      ? input.layers
      : buildCandidateLayersFromDocument(finalDocument);

  const hasTranslation =
    layers.some((l) => l.suggestedRole === 'translation') ||
    (isMultiLayerDocument(finalDocument) &&
      finalDocument.lines.some((line) => getEffectiveLineRoles(line).includes('translation')));
  const hasRomanization =
    layers.some((l) => l.suggestedRole === 'romanization') ||
    (isMultiLayerDocument(finalDocument) &&
      finalDocument.lines.some((line) => getEffectiveLineRoles(line).includes('romanization')));

  return {
    id: input.id,
    provider: input.provider,
    title: input.title,
    artist: input.artist,
    album: input.album ?? '',
    durationSec: input.durationSec,
    lyricType,
    rawLyrics: input.rawLyrics,
    document: finalDocument,
    hasTranslation,
    hasRomanization,
    instrumental: Boolean(input.instrumental),
    likelyMatch: checkReasons.length === 0,
    checkReasons,
    sources: [input.provider],
    layers: layers.length > 0 ? layers : undefined,
    durationDiffSec: evalResult.durationDiffSec,
    titleSimilarity: evalResult.titleSimilarity,
    artistSimilarity: evalResult.artistSimilarity,
    versionMismatch: evalResult.versionMismatch,
    partNumberMismatch: evalResult.partNumberMismatch,
    timestampSanityIssues: timestampSanityIssues.length > 0 ? timestampSanityIssues : undefined,
    attribution: input.attribution,
    sourceUrl: input.sourceUrl,
    videoId: input.videoId,
    creditNotes: input.creditNotes,
  };
}
