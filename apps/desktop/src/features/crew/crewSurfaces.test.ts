import { describe, expect, it } from 'vitest';
import themeCss from './crewTheme.css?raw';

/** Every stylesheet of the 協作 page. */
const SHEETS = Object.entries(
  import.meta.glob<string>('./**/*.module.css', { query: '?raw', import: 'default', eager: true }),
);

/** Colors that stay solid over a wallpaper. */
const SOLID = /^var\(--(color-surface|color-surface-raised|color-surface-muted|cc-bg-app)\)/;

/** A block of `css` from `start` to the line that closes it. */
function block(css: string, start: string): string {
  const at = css.indexOf(start);
  expect(at, start).toBeGreaterThanOrEqual(0);
  return css.slice(at, css.indexOf('\n}', at));
}

describe('the 協作 page over a wallpaper', () => {
  it('paints no pane, block or mark in a solid surface color', () => {
    expect(SHEETS.length).toBeGreaterThan(40);
    const solid = SHEETS.flatMap(([path, css]) =>
      [...css.matchAll(/background(?:-color)?:\s*([^;]+);/g)]
        .map((match) => match[1]?.trim() ?? '')
        .filter((value) => SOLID.test(value))
        .map((value) => `${path}: ${value}`),
    );
    expect(solid).toEqual([]);
  });

  it('clears the canvas, the raised tint and the gaps a wallpaper shows through', () => {
    const scope = block(themeCss, ':root[data-wallpaper] {');
    for (const token of ['canvas', 'ring-gap']) {
      expect(scope).toContain(`--crew-${token}: transparent;`);
    }
    for (const token of ['pane', 'card', 'card-2', 'well'])
      expect(scope).toContain(`--crew-${token}:`);
  });

  it('lays every overlay on the app’s glass, solid where no blur is drawn behind it', () => {
    expect(themeCss).toContain('--crew-sheet: var(--color-sheet);');
    expect(themeCss).toContain('--crew-overlay: var(--color-floating);');
    const fallback = block(themeCss, '@supports not');
    expect(fallback).toContain('--crew-sheet: var(--color-floating-thick);');
    expect(fallback).toContain('--crew-overlay: var(--color-floating-thick);');
    const scope = block(themeCss, '[data-crew-glass] {');
    for (const token of ['pane', 'card', 'card-2', 'well']) {
      expect(scope, token).toMatch(new RegExp(`--crew-${token}: var\\(--crew-glass-[a-z]+\\);`));
    }
  });

  it('blurs under whatever is drawn on that glass', () => {
    for (const [path, css] of SHEETS) {
      for (const material of ['sheet', 'overlay']) {
        if (!css.includes(`background: var(--crew-${material});`)) continue;
        expect(css, path).toContain(`-webkit-backdrop-filter: var(--crew-${material}-blur);`);
      }
    }
  });
});
