import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { describe, expect, it } from 'vitest';

const ROOT = join(process.cwd(), 'src');
const sheets = readdirSync(ROOT, { recursive: true, encoding: 'utf8' })
  .filter((path) => path.endsWith('.css'))
  .map((path) => [path, readFileSync(join(ROOT, path), 'utf8')] as const);

const NOT_A_NAME =
  /^(?:none|infinite|linear|ease(?:-in|-out|-in-out)?|step-start|step-end|forwards|backwards|both|normal|reverse|alternate(?:-reverse)?|running|paused|-?[\d.]+m?s|[\d.]+)$/;

/** A shared preset from ui/motion.css: the name is in the custom property, which is kept as is. */
const PRESET = /^var\(--motion-[a-z-]+\)$/;

function hasKeyframesName(value: string): boolean {
  if (PRESET.test(value.trim())) return true;
  const words = value
    .replace(/[a-z-]+\([^)]*\)/g, ' ')
    .split(/[\s,]+/)
    .filter(Boolean);
  return words.includes('none') || words.some((word) => !NOT_A_NAME.test(word));
}

describe('stylesheets', () => {
  it('names the keyframes in every animation shorthand, which the production build requires', () => {
    expect(sheets.length).toBeGreaterThan(50);
    const unnamed = sheets.flatMap(([path, css]) =>
      [...css.matchAll(/(?:^|[\s;{])animation:\s*([^;}]+)/g)]
        .filter((match) => !hasKeyframesName(match[1] ?? ''))
        .map((match) => `${path}: ${match[1]}`),
    );
    expect(unnamed).toEqual([]);
  });

  it('gives every motion preset keyframes that exist, and uses only presets that exist', () => {
    const motion = sheets.find(([path]) => path.endsWith('motion.css'))?.[1] ?? '';
    const keyframes = new Set(
      [...motion.matchAll(/@keyframes ([\w-]+)/g)].map((match) => match[1]),
    );
    const presets = new Map(
      [...motion.matchAll(/(--motion-[a-z-]+):\s*([\w-]+)/g)].map((match) => [match[1], match[2]]),
    );
    expect(presets.size).toBeGreaterThan(5);
    expect([...presets].filter(([, name]) => !keyframes.has(name))).toEqual([]);
    const unknown = sheets.flatMap(([path, css]) =>
      [...css.matchAll(/var\((--motion-[a-z-]+)\)/g)]
        .filter((match) => !presets.has(match[1]) && match[1] !== '--motion-scale')
        .map((match) => `${path}: ${match[1]}`),
    );
    expect(unknown).toEqual([]);
  });
});
