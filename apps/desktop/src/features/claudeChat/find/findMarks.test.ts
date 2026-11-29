import { describe, expect, it } from 'vitest';
import transcript from '../ChatTranscript.module.css?raw';
import theme from '../chatTheme.css?raw';

/** The light and the dark value of a theme token written as hex colours. */
function token(name: string): [string, string] {
  const value = new RegExp(`${name}:\\s*([^;]+);`).exec(theme)?.[1]?.trim() ?? '';
  const pair = /^light-dark\((#[0-9a-f]{6}),\s*(#[0-9a-f]{6})\)$/i.exec(value);
  if (pair?.[1] && pair[2]) return [pair[1], pair[2]];
  if (/^#[0-9a-f]{6}$/i.test(value)) return [value, value];
  throw new Error(`${name} is not a hex colour: ${value}`);
}

/** WCAG 2 relative luminance. */
function luminance(hex: string): number {
  const [red, green, blue] = [1, 3, 5].map((at) => {
    const channel = Number.parseInt(hex.slice(at, at + 2), 16) / 255;
    return channel <= 0.04045 ? channel / 12.92 : ((channel + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * (red ?? 0) + 0.7152 * (green ?? 0) + 0.0722 * (blue ?? 0);
}

function contrast(first: string, second: string): number {
  const [light, dark] = [luminance(first), luminance(second)].sort((a, b) => b - a);
  return ((light ?? 0) + 0.05) / ((dark ?? 0) + 0.05);
}

describe('find marks in the person’s own bubble', () => {
  it('keep their text readable in light and dark, the current one too', () => {
    const text = token('--cc-mark-bubble-text');
    for (const fill of ['--cc-mark-bubble', '--cc-mark-bubble-active']) {
      const [light, dark] = token(fill);
      expect(contrast(light, text[0]), `${fill} light`).toBeGreaterThanOrEqual(4.5);
      expect(contrast(dark, text[1]), `${fill} dark`).toBeGreaterThanOrEqual(4.5);
    }
  });

  it('tell the current match from the others', () => {
    expect(token('--cc-mark-bubble-active')).not.toEqual(token('--cc-mark-bubble'));
  });

  it('are what the bubble’s matches are drawn with', () => {
    const rule = (mark: string) =>
      new RegExp(`\\.bubble ::highlight\\(${mark}\\) \\{([^}]*)\\}`).exec(transcript)?.[1] ?? '';
    expect(rule('cm-find')).toContain('var(--cc-mark-bubble)');
    expect(rule('cm-find-active')).toContain('var(--cc-mark-bubble-active)');
    for (const mark of ['cm-find', 'cm-find-active']) {
      expect(rule(mark)).toContain('color: var(--cc-mark-bubble-text)');
      expect(transcript).toContain(`.log .bubble::highlight(${mark}),`);
    }
  });
});
