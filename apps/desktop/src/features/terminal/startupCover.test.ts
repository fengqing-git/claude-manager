import { describe, expect, it } from 'vitest';
import wallpaperCss from '@/features/wallpaper/wallpaper.css?raw';
import tabCss from './TabContent.module.css?raw';

/** The block of declarations in `source` that applies while a wallpaper shows. */
function wallpaperBlock(source: string): string {
  const start = source.indexOf(':root[data-wallpaper] {');
  expect(start).toBeGreaterThanOrEqual(0);
  return source.slice(start, source.indexOf('\n}', start));
}

/** The declarations of the rule whose selector is exactly `selector`. */
function rule(css: string, selector: string): string {
  const start = css.indexOf(`${selector} {`);
  expect(start, selector).toBeGreaterThanOrEqual(0);
  return css.slice(start, css.indexOf('}', start));
}

describe('what covers a tab while it starts, over a wallpaper', () => {
  it('is the card itself, so the picture shows behind the progress', () => {
    expect(rule(tabCss, '.overlay')).toContain('background: var(--color-surface-cover);');
    expect(wallpaperBlock(wallpaperCss)).toContain('--color-surface-cover: transparent;');
  });

  it('fades the terminal under it out, by opacity alone', () => {
    const hidden = rule(tabCss, ':root[data-wallpaper] .terminalLayer[data-overlaid] > *');
    expect(hidden).toContain('opacity: 0;');
    expect(hidden).not.toMatch(/visibility|display/);
  });
});
