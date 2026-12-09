import { describe, expect, it } from 'vitest';
import theme from '../../crewTheme.css?raw';
import card from './CardQuota.module.css?raw';
import lines from './QuotaLines.module.css?raw';
import track from './QuotaTrack.module.css?raw';

/** The declarations of the first rule that lists exactly `selector`. */
function rule(css: string, selector: string): string {
  const escaped = selector.replace(/[.[\]]/g, '\\$&');
  const start = css.search(new RegExp(`(^|[\\n,])\\s*${escaped}\\s*[,{]`));
  expect(start, selector).toBeGreaterThanOrEqual(0);
  const open = css.indexOf('{', start);
  return css.slice(open, css.indexOf('}', open));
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

const QUIET = 'color: var(--crew-text-4)';

describe('a stale reading’s look', () => {
  it('greys every word of a window on a card and in the editor, its tone let go', () => {
    for (const selector of [
      '.group[data-stale]',
      '[data-stale] .label',
      '[data-stale] .value',
      '[data-stale] .reset',
    ]) {
      expect(rule(card, selector), selector).toContain(QUIET);
    }
    for (const selector of ['.line[data-stale] .label', '.line[data-stale] .value']) {
      expect(rule(lines, selector), selector).toContain(QUIET);
    }
    // After the tones, so amber and red give way to the grey.
    expect(card.indexOf('[data-stale] .value')).toBeGreaterThan(card.indexOf('[data-tone="full"]'));
    expect(lines.indexOf('.line[data-stale] .value')).toBeGreaterThan(
      lines.indexOf('.line[data-tone="full"]'),
    );
  });

  it('draws its bar in the same grey, faintly, whatever its tone', () => {
    expect(rule(track, '.track[data-stale]')).toContain('--_fill: var(--crew-text-4)');
    expect(track.indexOf('.track[data-stale]')).toBeGreaterThan(
      track.indexOf('.track[data-tone="full"]'),
    );
  });

  it('keeps that grey readable on a card in light and dark', () => {
    const [quietLight, quietDark] = lightDark(theme, '--crew-text-4');
    const [cardLight, cardDark] = lightDark(theme, '--crew-card');
    expect(contrast(quietLight, cardLight)).toBeGreaterThanOrEqual(4.5);
    expect(contrast(quietDark, cardDark)).toBeGreaterThanOrEqual(4.5);
  });
});
