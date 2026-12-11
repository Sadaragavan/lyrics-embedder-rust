import { describe, expect, it } from 'vitest';
import {
  getCandidateLayerColumns,
  mergeCandidateWithDocument,
  mergeLayers,
} from '../../src/shared/alignment';
import { parseLyrics } from '../../src/shared/lyrics';
import type { CandidateLayerColumn } from '../../src/shared/types';

describe('layerMerge', () => {
  it('merges primary and translation columns within timestamp tolerance and enforces canonical role order', () => {
    const currentDoc = parseLyrics('');
    const columns: CandidateLayerColumn[] = [
      {
        id: 'orig',
        label: 'Original',
        suggestedRole: 'primary',
        rawLyrics: '[00:10.00]Hello\n[00:15.00]World',
        document: parseLyrics('[00:10.00]Hello\n[00:15.00]World'),
      },
      {
        id: 'roma',
        label: 'Romanization',
        suggestedRole: 'romanization',
        rawLyrics: '[00:10.04]he-lo\n[00:15.02]wa-ru-do',
        document: parseLyrics('[00:10.04]he-lo\n[00:15.02]wa-ru-do'),
      },
      {
        id: 'trans',
        label: 'Translation',
        suggestedRole: 'translation',
        rawLyrics: '[00:10.03]Hola\n[00:15.04]Mundo',
        document: parseLyrics('[00:10.03]Hola\n[00:15.04]Mundo'),
      },
    ];

    const res = mergeLayers({
      currentDoc,
      columns,
      mappings: [
        { columnId: 'orig', targetRole: 'primary' },
        { columnId: 'roma', targetRole: 'romanization' },
        { columnId: 'trans', targetRole: 'translation' },
      ],
      toleranceMs: 50,
    });

    expect(res.canApply).toBe(true);
    expect(res.hasDataLoss).toBe(false);
    expect(res.document.lines[0]!.roles).toEqual(['primary', 'translation', 'romanization']);
    expect(res.document.lines[0]!.texts).toEqual(['Hello', 'Hola', 'he-lo']);
  });

  it('rejects assigning two columns to the same singular role', () => {
    const doc = parseLyrics('[00:10.00]One');
    const colA: CandidateLayerColumn = {
      id: 'a',
      label: 'A',
      suggestedRole: 'translation',
      rawLyrics: '[00:10.00]Uno',
      document: parseLyrics('[00:10.00]Uno'),
    };
    const colB: CandidateLayerColumn = {
      id: 'b',
      label: 'B',
      suggestedRole: 'translation',
      rawLyrics: '[00:10.00]Un',
      document: parseLyrics('[00:10.00]Un'),
    };
    const res = mergeLayers({
      currentDoc: doc,
      columns: [colA, colB],
      mappings: [
        { columnId: 'a', targetRole: 'translation' },
        { columnId: 'b', targetRole: 'translation' },
      ],
    });
    expect(res.canApply).toBe(false);
    expect(res.reason).toContain('translation');
  });

  it('requires a primary column when current document is empty', () => {
    const res = mergeLayers({
      currentDoc: parseLyrics(''),
      columns: [
        {
          id: 'tr',
          label: 'Translation',
          suggestedRole: 'translation',
          rawLyrics: '[00:10.00]Hi',
          document: parseLyrics('[00:10.00]Hi'),
        },
      ],
      mappings: [{ columnId: 'tr', targetRole: 'translation' }],
    });
    expect(res.canApply).toBe(false);
    expect(res.reason).toContain('primary');
  });

  it('preserves multiple untouched extra layers and handles col.document fallback when rawLyrics is blank', () => {
    const currentDoc = {
      type: 'synced' as const,
      metadata: [],
      offsetAppliedMs: 0,
      lines: [
        {
          timeMs: 10000,
          texts: ['Primary', 'Extra 1', 'Extra 2'],
          roles: ['primary' as const, 'extra' as const, 'extra' as const],
        },
      ],
    };

    const incomingCol: CandidateLayerColumn = {
      id: 'tr',
      label: 'Translation',
      suggestedRole: 'translation',
      rawLyrics: '',
      document: parseLyrics('[00:10.00]Translated'),
    };

    const res = mergeLayers({
      currentDoc,
      columns: [incomingCol],
      mappings: [{ columnId: 'tr', targetRole: 'translation' }],
      toleranceMs: 800,
    });

    expect(res.canApply).toBe(true);
    expect(res.document.lines[0]!.roles).toEqual(['primary', 'translation', 'extra', 'extra']);
    expect(res.document.lines[0]!.texts).toEqual(['Primary', 'Translated', 'Extra 1', 'Extra 2']);
  });

  it('supports line-order mode for plain candidates and flags data loss on overwrite', () => {
    const currentDoc = parseLyrics('One\nTwo');
    const cand = {
      document: parseLyrics('Uno\nDos'),
    };
    const cols = getCandidateLayerColumns(cand);
    const res = mergeCandidateWithDocument(currentDoc, cand, [
      { columnId: cols[0]!.id, targetRole: 'primary' },
    ]);
    expect(res.canApply).toBe(true);
    expect(res.hasDataLoss).toBe(true);
    expect(res.document.lines.map((l) => l.texts[0])).toEqual(['Uno', 'Dos']);
  });
});
