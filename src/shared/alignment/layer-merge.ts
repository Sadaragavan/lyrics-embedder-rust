import type {
  CandidateColumnTargetRole,
  CandidateLayerColumn,
  LyricDocument,
  LyricLayerRole,
  LyricLine,
  ProviderSearchCandidate,
} from '../types';
import {
  findAllRoleIndices,
  getEffectiveLineRoles,
  hasWordTimestamps,
  normalizeLyrics,
  parseLyrics,
  reorderByRolePriority,
  stripWordTimestamps,
} from '../lyrics';
import { buildCandidateLayersFromDocument } from '../matching';

export const ALLOWED_MERGE_TOLERANCES = [50, 150, 300, 500, 800] as const;
export const DEFAULT_MERGE_TOLERANCE_MS = 50;

export type LayerAlignmentMode = 'timestamp' | 'line-order';

export interface CandidateColumnMapping {
  columnId: string;
  targetRole: CandidateColumnTargetRole;
}

export interface LayerMergeInput {
  currentDoc: LyricDocument;
  columns: readonly CandidateLayerColumn[];
  mappings: readonly CandidateColumnMapping[];
  alignmentMode?: LayerAlignmentMode;
  toleranceMs?: number;
}

export interface LayerMergeResult {
  canApply: boolean;
  reason?: string;
  document: LyricDocument;
  lineRoles: LyricLayerRole[][];
  unmatchedIncoming: number;
  unmatchedExisting: number;
  matchedCount: number;
  hasDataLoss: boolean;
  rolesReplaced: boolean;
}

interface ParsedLayerLine {
  timeMs: number | null;
  text: string;
}

function validateTolerance(toleranceMs?: number): number {
  if (toleranceMs !== undefined && (ALLOWED_MERGE_TOLERANCES as readonly number[]).includes(toleranceMs)) {
    return toleranceMs;
  }
  return DEFAULT_MERGE_TOLERANCE_MS;
}

function isEmptyDocument(doc: LyricDocument): boolean {
  return doc.type === 'empty' || doc.lines.every((line) => line.texts.every((t) => t.trim().length === 0));
}

function extractLinesFromColumn(col: CandidateLayerColumn): ParsedLayerLine[] {
  const doc = col.rawLyrics.trim().length > 0 ? parseLyrics(col.rawLyrics) : col.document;
  const out: ParsedLayerLine[] = [];
  for (const line of doc.lines) {
    const primaryText = line.texts[0] ?? '';
    if (stripWordTimestamps(primaryText).length === 0 && line.timeMs === null) {
      continue;
    }
    if (primaryText.trim().length === 0) {
      continue;
    }
    out.push({ timeMs: line.timeMs, text: primaryText });
  }
  return out;
}

function extractExistingRoleLines(doc: LyricDocument, role: LyricLayerRole): ParsedLayerLine[][] {
  const maxOccurrences = doc.lines.reduce((max, line) => {
    const roles = getEffectiveLineRoles(line);
    return Math.max(max, findAllRoleIndices(roles, role).length);
  }, 0);

  const slots: ParsedLayerLine[][] = [];
  for (let occ = 0; occ < maxOccurrences; occ += 1) {
    const lines: ParsedLayerLine[] = [];
    for (const line of doc.lines) {
      const roles = getEffectiveLineRoles(line);
      const indices = findAllRoleIndices(roles, role);
      const idx = indices[occ];
      const text = idx !== undefined ? (line.texts[idx] ?? '') : '';
      if (text.trim().length > 0) {
        lines.push({ timeMs: line.timeMs, text });
      }
    }
    if (lines.length > 0) {
      slots.push(lines);
    }
  }
  return slots;
}

function alignByTimestamp(
  baseLines: readonly ParsedLayerLine[],
  incomingLines: readonly ParsedLayerLine[],
  toleranceMs: number,
): { matchedByBaseIdx: Map<number, string>; unmatchedCount: number; matchedCount: number } {
  const matchedByBaseIdx = new Map<number, string>();
  const usedIncoming = new Set<number>();

  // Greedy best-match by closest timestamp difference across all pairs within tolerance.
  const pairs: Array<{ baseIdx: number; incIdx: number; diff: number }> = [];
  for (let bi = 0; bi < baseLines.length; bi += 1) {
    const bTime = baseLines[bi]!.timeMs;
    if (bTime === null) continue;
    for (let ii = 0; ii < incomingLines.length; ii += 1) {
      const iTime = incomingLines[ii]!.timeMs;
      if (iTime === null) continue;
      const diff = Math.abs(bTime - iTime);
      if (diff <= toleranceMs) {
        pairs.push({ baseIdx: bi, incIdx: ii, diff });
      }
    }
  }

  pairs.sort((a, b) => a.diff - b.diff || a.baseIdx - b.baseIdx || a.incIdx - b.incIdx);

  for (const pair of pairs) {
    if (matchedByBaseIdx.has(pair.baseIdx) || usedIncoming.has(pair.incIdx)) {
      continue;
    }
    matchedByBaseIdx.set(pair.baseIdx, incomingLines[pair.incIdx]!.text);
    usedIncoming.add(pair.incIdx);
  }

  return {
    matchedByBaseIdx,
    unmatchedCount: incomingLines.length - usedIncoming.size,
    matchedCount: usedIncoming.size,
  };
}

function alignByLineOrder(
  baseLines: readonly ParsedLayerLine[],
  incomingLines: readonly ParsedLayerLine[],
): { matchedByBaseIdx: Map<number, string>; unmatchedCount: number; matchedCount: number } {
  const matchedByBaseIdx = new Map<number, string>();
  const count = Math.min(baseLines.length, incomingLines.length);
  for (let i = 0; i < count; i += 1) {
    matchedByBaseIdx.set(i, incomingLines[i]!.text);
  }
  return {
    matchedByBaseIdx,
    unmatchedCount: Math.max(0, incomingLines.length - count),
    matchedCount: count,
  };
}

/** Merges selected candidate columns into the current document with conflict and data-loss checks. */
export function mergeLayers(input: LayerMergeInput): LayerMergeResult {
  const toleranceMs = validateTolerance(input.toleranceMs);
  const alignmentMode: LayerAlignmentMode = input.alignmentMode ?? 'timestamp';

  const colById = new Map(input.columns.map((c) => [c.id, c]));
  const activeMappings = input.mappings.filter((m) => m.targetRole !== 'none' && colById.has(m.columnId));

  // Ensure no two non-'extra' columns claim the exact same target role.
  const usedSingularRoles = new Set<LyricLayerRole>();
  for (const m of activeMappings) {
    const role = m.targetRole as LyricLayerRole;
    if (role !== 'extra') {
      if (usedSingularRoles.has(role)) {
        return {
          canApply: false,
          reason: `Multiple columns assigned to role '${role}'`,
          document: input.currentDoc,
          lineRoles: input.currentDoc.lines.map((l) => getEffectiveLineRoles(l)),
          unmatchedIncoming: 0,
          unmatchedExisting: 0,
          matchedCount: 0,
          hasDataLoss: false,
          rolesReplaced: false,
        };
      }
      usedSingularRoles.add(role);
    }
  }

  const primaryMapping = activeMappings.find((m) => m.targetRole === 'primary');
  const currentIsEmpty = isEmptyDocument(input.currentDoc);

  if (currentIsEmpty && !primaryMapping) {
    return {
      canApply: false,
      reason: 'Empty track requires a primary column',
      document: input.currentDoc,
      lineRoles: [],
      unmatchedIncoming: 0,
      unmatchedExisting: 0,
      matchedCount: 0,
      hasDataLoss: false,
      rolesReplaced: false,
    };
  }

  const baseLines: ParsedLayerLine[] = primaryMapping
    ? extractLinesFromColumn(colById.get(primaryMapping.columnId)!)
    : extractExistingRoleLines(input.currentDoc, 'primary')[0] ?? [];

  const nonPrimaryIncoming = activeMappings
    .filter((m) => m.targetRole !== 'primary')
    .map((m) => ({
      role: m.targetRole as LyricLayerRole,
      lines: extractLinesFromColumn(colById.get(m.columnId)!),
    }));

  const existingUntouchedRoles: Array<{ role: LyricLayerRole; lines: ParsedLayerLine[] }> = [];
  for (const role of ['translation', 'romanization', 'extra'] as const) {
    if (role !== 'extra' && usedSingularRoles.has(role)) {
      continue;
    }
    const slots = extractExistingRoleLines(input.currentDoc, role);
    for (const slotLines of slots) {
      existingUntouchedRoles.push({ role, lines: slotLines });
    }
  }

  if (alignmentMode === 'timestamp') {
    const allStreams = [baseLines, ...nonPrimaryIncoming.map((x) => x.lines), ...existingUntouchedRoles.map((x) => x.lines)];
    const missingTiming = allStreams.some((stream) =>
      stream.some((line) => line.timeMs === null || !Number.isFinite(line.timeMs)),
    );
    if (missingTiming) {
      return {
        canApply: false,
        reason: 'Timestamp alignment requires all lines to have timestamps',
        document: input.currentDoc,
        lineRoles: input.currentDoc.lines.map((l) => getEffectiveLineRoles(l)),
        unmatchedIncoming: 0,
        unmatchedExisting: 0,
        matchedCount: 0,
        hasDataLoss: false,
        rolesReplaced: false,
      };
    }
  } else if (!primaryMapping) {
    const countMismatch = nonPrimaryIncoming.some((inc) => inc.lines.length !== baseLines.length);
    if (countMismatch) {
      return {
        canApply: false,
        reason: 'Line order alignment requires equal non-empty line counts',
        document: input.currentDoc,
        lineRoles: input.currentDoc.lines.map((l) => getEffectiveLineRoles(l)),
        unmatchedIncoming: 0,
        unmatchedExisting: 0,
        matchedCount: 0,
        hasDataLoss: false,
        rolesReplaced: false,
      };
    }
  }

  const perLineSlots: Array<Array<{ text: string; role: LyricLayerRole }>> = baseLines.map((b) => [
    { text: b.text, role: 'primary' },
  ]);

  let unmatchedIncoming = 0;
  let unmatchedExisting = 0;
  let matchedCount = primaryMapping ? baseLines.length : 0;

  for (const inc of nonPrimaryIncoming) {
    const aligned =
      alignmentMode === 'timestamp'
        ? alignByTimestamp(baseLines, inc.lines, toleranceMs)
        : alignByLineOrder(baseLines, inc.lines);
    unmatchedIncoming += aligned.unmatchedCount;
    matchedCount += aligned.matchedCount;
    aligned.matchedByBaseIdx.forEach((text, baseIdx) => {
      perLineSlots[baseIdx]!.push({ text, role: inc.role });
    });
  }

  for (const existing of existingUntouchedRoles) {
    const aligned =
      alignmentMode === 'timestamp'
        ? alignByTimestamp(baseLines, existing.lines, toleranceMs)
        : alignByLineOrder(baseLines, existing.lines);
    unmatchedExisting += aligned.unmatchedCount;
    aligned.matchedByBaseIdx.forEach((text, baseIdx) => {
      perLineSlots[baseIdx]!.push({ text, role: existing.role });
    });
  }

  const mergedLines: LyricLine[] = baseLines.map((base, idx) => {
    const slot = perLineSlots[idx]!;
    const ordered = reorderByRolePriority(
      slot.map((s) => s.text),
      slot.map((s) => s.role),
    );
    return {
      timeMs: base.timeMs,
      texts: ordered.texts,
      roles: ordered.roles,
    };
  });

  const keepWord = mergedLines.some((l) => l.texts.some((t) => hasWordTimestamps(t)));
  const rawDoc: LyricDocument = {
    type: keepWord ? 'word' : baseLines.some((l) => l.timeMs !== null) ? 'synced' : 'plain',
    lines: mergedLines,
    metadata: primaryMapping
      ? colById.get(primaryMapping.columnId)!.document.metadata
      : input.currentDoc.metadata,
    offsetAppliedMs: 0,
  };

  const finalDoc =
    alignmentMode === 'timestamp'
      ? normalizeLyrics(rawDoc, { keepWordTimestamps: keepWord })
      : rawDoc;

  const lineRoles = finalDoc.lines.map((l) => getEffectiveLineRoles(l));

  // Detect whether applying overwrites existing non-empty user content.
  const existingPrimaryCount = extractExistingRoleLines(input.currentDoc, 'primary')[0]?.length ?? 0;
  const primaryOverwritten = Boolean(primaryMapping) && !currentIsEmpty && existingPrimaryCount > 0;
  let overwrittenIncomingRole = false;
  for (const inc of nonPrimaryIncoming) {
    const existingForRole = extractExistingRoleLines(input.currentDoc, inc.role)[0] ?? [];
    if (existingForRole.length > 0) {
      overwrittenIncomingRole = true;
    }
  }
  const hasDataLoss = primaryOverwritten || overwrittenIncomingRole || unmatchedExisting > 0;

  return {
    canApply: true,
    document: finalDoc,
    lineRoles,
    unmatchedIncoming,
    unmatchedExisting,
    matchedCount,
    hasDataLoss,
    rolesReplaced: hasDataLoss,
  };
}

/** Extracts normalized layer columns from a provider candidate. */
export function getCandidateLayerColumns(candidate: Pick<ProviderSearchCandidate, 'layers' | 'document'>): CandidateLayerColumn[] {
  if (candidate.layers && candidate.layers.length > 0) {
    return candidate.layers;
  }
  return buildCandidateLayersFromDocument(candidate.document);
}

/** Picks the alignment strategy matching column and document timestamp availability. */
export function resolveCandidateAlignmentMode(
  currentDoc: LyricDocument,
  columns: readonly CandidateLayerColumn[],
  mappings: readonly CandidateColumnMapping[],
): LayerAlignmentMode {
  const colById = new Map(columns.map((c) => [c.id, c]));
  const active = mappings.filter((m) => m.targetRole !== 'none' && colById.has(m.columnId));
  const hasNewPrimary = active.some((m) => m.targetRole === 'primary');

  const selectedLackTimestamps = active.some((m) => {
    const col = colById.get(m.columnId)!;
    const lines = extractLinesFromColumn(col);
    return lines.some((line) => line.timeMs === null);
  });

  if (
    selectedLackTimestamps &&
    (hasNewPrimary || currentDoc.type === 'plain' || isEmptyDocument(currentDoc))
  ) {
    return 'line-order';
  }

  return 'timestamp';
}

/** Convenience wrapper merging a search candidate directly into the current editor document. */
export function mergeCandidateWithDocument(
  currentDoc: LyricDocument,
  candidate: Pick<ProviderSearchCandidate, 'layers' | 'document'>,
  mappings?: readonly CandidateColumnMapping[],
  toleranceMs = DEFAULT_MERGE_TOLERANCE_MS,
): LayerMergeResult {
  const columns = getCandidateLayerColumns(candidate);
  const resolvedMappings: readonly CandidateColumnMapping[] =
    mappings ??
    columns.map((col) => ({
      columnId: col.id,
      targetRole: col.suggestedRole,
    }));
  const alignmentMode = resolveCandidateAlignmentMode(currentDoc, columns, resolvedMappings);
  return mergeLayers({
    currentDoc,
    columns,
    mappings: resolvedMappings,
    alignmentMode,
    toleranceMs,
  });
}
