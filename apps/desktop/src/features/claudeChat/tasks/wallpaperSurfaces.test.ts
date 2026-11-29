import { describe, expect, it } from 'vitest';
import { INSET, panelSurfaces, type Tint } from '@/features/wallpaper/surfaces';
import { contrast, over, type Rgb, type Tones, UNKNOWN_TONES } from '@/features/wallpaper/tones';
import wallpaperCss from '@/features/wallpaper/wallpaper.css?raw';
import type { ResolvedTheme } from '@/lib/useResolvedTheme';
import chatViewCss from '../ChatView.module.css?raw';
import chatCss from '../chatTheme.css?raw';
import panelCss from '../kit/SidePanel.module.css?raw';

/** The background tasks panel's own stylesheets, by file name. */
const TASKS = Object.fromEntries(
  Object.entries(
    import.meta.glob<string>('./*.module.css', { query: '?raw', import: 'default', eager: true }),
  ).map(([path, text]) => [path.replace('./', ''), text]),
);

const THEMES: ResolvedTheme[] = ['light', 'dark'];
const PICTURES: Tones[] = [
  UNKNOWN_TONES,
  { brightest: [255, 250, 240], darkest: [18, 12, 38] },
  { brightest: [140, 140, 140], darkest: [110, 110, 110] },
  { brightest: [255, 230, 0], darkest: [40, 0, 90] },
];
const DIMS = [0, 30, 80];

/** A task's row over a wallpaper, and the words on it: labels and times, then code. */
const ROW: Record<ResolvedTheme, Tint> = {
  light: { color: [0, 0, 0], alpha: 0.04 },
  dark: { color: [255, 255, 255], alpha: 0.045 },
};
const FAINT: Record<ResolvedTheme, Rgb> = { light: [64, 64, 70], dark: [212, 212, 218] };
const CODE: Record<ResolvedTheme, Rgb> = { light: [47, 47, 52], dark: [230, 230, 234] };

const on = (tint: Tint, under: Rgb) => over(tint.color, tint.alpha, under);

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

describe('the background tasks panel over a wallpaper', () => {
  it('stays clear beside the conversation, part of the same card', () => {
    expect(wallpaperBlock(chatCss)).toContain('--cc-bg-side: transparent;');
  });

  it('is a frosted sheet while it lies over part of the conversation', () => {
    const narrow = rule(
      panelCss,
      ':root[data-wallpaper] .slot[data-narrow]:not([data-wide]) .panel',
    );
    expect(narrow).toContain('background: var(--color-sheet);');
    expect(narrow).toContain('backdrop-filter: var(--blur-sheet);');
    expect(rule(panelCss, ':root[data-wallpaper] .scrim')).toContain(
      'background: var(--color-scrim);',
    );
  });

  it('is the card itself once it takes the whole chat area, the conversation out of sight', () => {
    const wide = rule(panelCss, ':root[data-wallpaper] .slot[data-wide] .panel');
    expect(wide).toContain('background: transparent;');
    expect(wide).toContain('backdrop-filter: none;');
    expect(rule(chatViewCss, ':root[data-wallpaper] .main[data-covered]')).toContain('opacity: 0;');
  });

  it('shades its rows and code as tints of the card, never solid slabs', () => {
    const block = wallpaperBlock(chatCss);
    expect(block).toContain(
      '--cc-task-row: light-dark(rgb(0 0 0 / 0.04), rgb(255 255 255 / 0.045));',
    );
    expect(block).toContain('--cc-task-code: var(--color-surface-inset);');
    expect(Object.keys(TASKS).length).toBeGreaterThan(3);
    const solid = Object.entries(TASKS).flatMap(([file, css]) =>
      [...css.matchAll(/background(?:-color)?:\s*([^;]+);/g)]
        .map((match) => match[1]?.trim() ?? '')
        .filter((value) =>
          /^(#[\da-f]{3,6}\b|var\(--(color-surface|color-surface-raised|color-surface-muted|cc-bg-app)\))/i.test(
            value,
          ),
        )
        .map((value) => `${file}: ${value}`),
    );
    expect(solid).toEqual([]);
  });

  it('keeps its faintest words on a row, and code in its block, at AA', () => {
    const block = wallpaperBlock(wallpaperCss);
    expect(block).toContain('--color-text-secondary: light-dark(#2f2f34, #e6e6ea);');
    expect(block).toContain('--color-text-tertiary: light-dark(#404046, #d4d4da);');
    for (const theme of THEMES) {
      for (const tones of PICTURES) {
        for (const dim of DIMS) {
          const row = on(ROW[theme], panelSurfaces(theme, dim, tones).underCard);
          expect(contrast(FAINT[theme], row), `${theme} words on a row`).toBeGreaterThanOrEqual(
            4.5,
          );
          const code = on(INSET[theme], row);
          expect(contrast(CODE[theme], code), `${theme} code`).toBeGreaterThanOrEqual(4.5);
        }
      }
    }
  });
});
