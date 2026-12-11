import type { LyricDocument, LyricLayerRole, LyricLine } from '../types';

/** Canonical display and serialization order of lyric layers. */
export const CANONICAL_ROLE_ORDER: readonly LyricLayerRole[] = [
  'primary',
  'translation',
  'romanization',
  'extra',
] as const;

const ROLE_PRIORITY: Record<LyricLayerRole, number> = {
  primary: 0,
  translation: 1,
  romanization: 2,
  extra: 3,
};

/** Default positional role mapping when explicit roles are absent. */
export function defaultRoleForIndex(index: number): LyricLayerRole {
  if (index === 0) return 'primary';
  if (index === 1) return 'translation';
  if (index === 2) return 'romanization';
  return 'extra';
}

/** Resolves explicit or positional roles for every entry in a lyric line. */
export function getEffectiveLineRoles(
  line: Pick<LyricLine, 'texts' | 'roles'>,
): LyricLayerRole[] {
  if (line.roles && line.roles.length === line.texts.length) {
    return [...line.roles];
  }
  return line.texts.map((_, index) => defaultRoleForIndex(index));
}

/**
 * Stably reorders parallel `texts` and `roles` arrays into canonical
 * `primary -> translation -> romanization -> extra` order.
 */
export function reorderByRolePriority(
  texts: readonly string[],
  roles?: readonly LyricLayerRole[],
): { texts: string[]; roles: LyricLayerRole[] } {
  if (!roles || roles.length !== texts.length) {
    return {
      texts: [...texts],
      roles: texts.map((_, index) => defaultRoleForIndex(index)),
    };
  }

  const pairs = texts.map((text, index) => ({
    text,
    role: roles[index]!,
    originalIndex: index,
  }));

  pairs.sort((a, b) => {
    const priorityDiff = ROLE_PRIORITY[a.role] - ROLE_PRIORITY[b.role];
    return priorityDiff !== 0 ? priorityDiff : a.originalIndex - b.originalIndex;
  });

  return {
    texts: pairs.map((p) => p.text),
    roles: pairs.map((p) => p.role),
  };
}

/** Finds the 0-based slot index for the `nth` occurrence of `role`, or `-1`. */
export function findNthRoleIndex(
  roles: readonly LyricLayerRole[],
  role: LyricLayerRole,
  nth = 0,
): number {
  let seen = 0;
  for (let i = 0; i < roles.length; i += 1) {
    if (roles[i] === role) {
      if (seen === nth) {
        return i;
      }
      seen += 1;
    }
  }
  return -1;
}

/** Returns all slot indices holding `role` in document order. */
export function findAllRoleIndices(
  roles: readonly LyricLayerRole[],
  role: LyricLayerRole,
): number[] {
  const indices: number[] = [];
  for (let i = 0; i < roles.length; i += 1) {
    if (roles[i] === role) {
      indices.push(i);
    }
  }
  return indices;
}

/** Extracts per-line role arrays from a document using effective roles. */
export function extractLineRoles(doc: Pick<LyricDocument, 'lines'>): LyricLayerRole[][] {
  return doc.lines.map((line) => getEffectiveLineRoles(line));
}

/** Attaches validated role arrays to a document copy, enforcing canonical role ordering. */
export function attachLineRoles(
  doc: LyricDocument,
  lineRoles: ReadonlyArray<readonly LyricLayerRole[]>,
): LyricDocument {
  if (lineRoles.length !== doc.lines.length) {
    return {
      ...doc,
      lines: doc.lines.map((line) => ({ ...line, texts: [...line.texts], roles: line.roles ? [...line.roles] : undefined })),
    };
  }

  const lines: LyricLine[] = doc.lines.map((line, index) => {
    const assigned = lineRoles[index];
    if (!assigned || assigned.length !== line.texts.length) {
      return { ...line, texts: [...line.texts], roles: line.roles ? [...line.roles] : undefined };
    }
    const ordered = reorderByRolePriority(line.texts, assigned);
    return {
      timeMs: line.timeMs,
      texts: ordered.texts,
      roles: ordered.roles,
      unconfirmed: false,
    };
  });

  return {
    ...doc,
    lines,
  };
}

/** Returns true if any line has multiple layers or a non-primary role. */
export function isMultiLayerDocument(doc: Pick<LyricDocument, 'lines'>): boolean {
  for (const line of doc.lines) {
    if (line.texts.length > 1) {
      return true;
    }
    if (line.roles && line.roles.some((role) => role !== 'primary')) {
      return true;
    }
  }
  return false;
}
