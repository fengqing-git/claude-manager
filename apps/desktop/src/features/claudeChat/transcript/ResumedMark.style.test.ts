import { describe, expect, it } from 'vitest';
import tokens from '@/ui/tokens.css?raw';
import transcript from '../ChatTranscript.module.css?raw';
import theme from '../chatTheme.css?raw';
import css from './ResumedMark.module.css?raw';

/** The declarations of the first rule written for exactly `selector`. */
function rule(selector: string): string {
  const start = css.indexOf(`\n${selector} {`);
  expect(start, selector).toBeGreaterThanOrEqual(0);
  return css.slice(start, css.indexOf('}', start));
}

/** The light and the dark hex value `name` is first given in `source`. */
function lightDark(source: string, name: string): [string, string] {
  const pair = new RegExp(
    `${name}:\\s*light-dark\\((#[0-9a-f]{6}),\\s*(#[0-9a-f]{6})\\)`,
    'i',
  ).exec(source);
  expect(pair, name).not.toBeNull();
  return [pair?.[1] ?? '', pair?.[2] ?? ''];
}

/** WCAG 2 contrast of two hex colours. */
function contrast(first: string, second: string): number {
  const luminance = (hex: string) => {
    const [red, green, blue] = [1, 3, 5].map((at) => {
      const channel = Number.parseInt(hex.slice(at, at + 2), 16) / 255;
      return channel <= 0.04045 ? channel / 12.92 : ((channel + 0.055) / 1.055) ** 2.4;
    });
    return 0.2126 * (red ?? 0) + 0.7152 * (green ?? 0) + 0.0722 * (blue ?? 0);
  };
  const [light, dark] = [luminance(first), luminance(second)].sort((a, b) => b - a);
  return ((light ?? 0) + 0.05) / ((dark ?? 0) + 0.05);
}

const BOX =
  /(^|[\s;{])(border(-(top|right|bottom|left|width|style|color))?|background(-color)?|box-shadow)\s*:/;

describe('the mark where a conversation went on', () => {
  it('draws no box around itself or its words: no border, fill or shadow', () => {
    expect(rule('.mark')).not.toMatch(BOX);
    expect(rule('.label')).not.toMatch(BOX);
  });

  it('is a line of quiet words with a hairline each side that fades in from the edge', () => {
    expect(rule('.mark')).toContain('display: flex');
    expect(rule('.mark')).toContain('color: var(--cc-text-muted)');
    expect(rule('.mark')).toContain('font-size: var(--text-secondary)');
    expect(rule('.rule')).toContain('height: 1px');
    expect(rule('.rule')).toContain(
      'linear-gradient(to right, transparent, var(--cc-border-strong))',
    );
    expect(rule('.rule:last-child')).toContain(
      'linear-gradient(to left, transparent, var(--cc-border-strong))',
    );
    expect(css).toMatch(/@media \(min-resolution: 2dppx\) \{\s*\.rule \{\s*height: 0\.5px;/);
  });

  it('keeps to one line in a narrow window, the lines giving way first', () => {
    const label = rule('.label');
    for (const part of ['white-space: nowrap', 'text-overflow: ellipsis', 'overflow: hidden']) {
      expect(label).toContain(part);
    }
    expect(label).toContain('min-width: 0');
    expect(rule('.rule')).toMatch(/min-width: \d+px/);
  });

  it('stands as far from the reply above as from what follows', () => {
    expect(rule('.mark')).toMatch(/margin-block: [1-9]\d*px [1-9]\d*px/);
    // A reply's line of hidden actions would otherwise add its height above the mark.
    expect(transcript).toMatch(
      /\.turn\[data-line\]:not\(:has\(> \[data-text\]\)\) \+ \[data-resumed\] \{\s*margin-top: -\d+px;/,
    );
  });

  it('keeps its words at AA on the conversation’s surface, light and dark', () => {
    expect(theme).toContain('--cc-text-muted: var(--color-text-tertiary)');
    const [text, textDark] = lightDark(tokens, '--color-text-tertiary');
    const [surface, surfaceDark] = lightDark(tokens, '--color-surface');
    expect(contrast(text, surface)).toBeGreaterThanOrEqual(4.5);
    expect(contrast(textDark, surfaceDark)).toBeGreaterThanOrEqual(4.5);
  });
});
