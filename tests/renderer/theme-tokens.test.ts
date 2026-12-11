import fs from 'node:fs';
import path from 'node:path';
import { describe, expect, it } from 'vitest';

const HEX_COLOR_REGEX = /#(?:[0-9a-fA-F]{3}|[0-9a-fA-F]{4}|[0-9a-fA-F]{6}|[0-9a-fA-F]{8})\b/g;
const FUNC_COLOR_REGEX = /\b(?:rgb|rgba|hsl|hsla)\s*\(/gi;

function collectTsxFiles(dir: string, out: string[] = []): string[] {
  if (!fs.existsSync(dir)) return out;
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      collectTsxFiles(full, out);
    } else if (entry.isFile() && entry.name.endsWith('.tsx')) {
      out.push(full);
    }
  }
  return out;
}

describe('theme tokens enforcement', () => {
  it('defines all color tokens in theme.css and forbids hex/rgb/hsl color literals in renderer .tsx files', () => {
    const rendererRoot = path.resolve(process.cwd(), 'src/renderer/src');
    const themePath = path.join(rendererRoot, 'styles/theme.css');
    expect(fs.existsSync(themePath)).toBe(true);

    const tsxFiles = collectTsxFiles(rendererRoot);
    expect(tsxFiles.length).toBeGreaterThan(0);

    const violations: string[] = [];
    for (const file of tsxFiles) {
      const content = fs.readFileSync(file, 'utf8');
      const rel = path.relative(process.cwd(), file);
      const hexMatches = content.match(HEX_COLOR_REGEX);
      if (hexMatches) {
        violations.push(`${rel}: hex literal(s) ${hexMatches.join(', ')}`);
      }
      const funcMatches = content.match(FUNC_COLOR_REGEX);
      if (funcMatches) {
        violations.push(`${rel}: color function(s) ${funcMatches.join(', ')}`);
      }
    }

    expect(violations).toEqual([]);
  });
});
