import { describe, expect, it } from 'vitest';
import chatCss from '@/features/claudeChat/chatTheme.css?raw';
import type { ResolvedTheme } from '@/lib/useResolvedTheme';
import { INSET, PALETTES, panelSurfaces, parseHex, worstPixel } from './surfaces';
import { contrast, luminance, over, type Rgb, type Tones, UNKNOWN_TONES } from './tones';
import css from './wallpaper.css?raw';

const AA = 4.5;
/** Glyphs, rings and dots: WCAG's non-text contrast. */
const GLYPH = 3;
const THEMES: ResolvedTheme[] = ['light', 'dark'];
const PICTURES: Tones[] = [
  UNKNOWN_TONES,
  { brightest: [255, 250, 240], darkest: [18, 12, 38] },
  { brightest: [140, 140, 140], darkest: [110, 110, 110] },
  { brightest: [255, 230, 0], darkest: [40, 0, 90] },
];
const DIMS = [0, 30, 80];

/** Everything colored words can sit on: the sidebar, the page, a card and a block in it. */
function backings(theme: ResolvedTheme): Rgb[] {
  const palette = PALETTES[theme];
  return PICTURES.flatMap((tones) =>
    DIMS.flatMap((dim) => {
      const surfaces = panelSurfaces(theme, dim, tones);
      const sidebar = over(palette.sidebar, surfaces.sidebar, worstPixel(theme, dim, tones));
      const content = over(palette.content, surfaces.content, sidebar);
      const inset = over(INSET[theme].color, INSET[theme].alpha, surfaces.underCard);
      return [sidebar, content, surfaces.underCard, inset];
    }),
  );
}

function wallpaperBlock(source: string): string {
  const start = source.indexOf(':root[data-wallpaper] {');
  expect(start).toBeGreaterThanOrEqual(0);
  return source.slice(start, source.indexOf('\n}', start));
}

/** Every `--name: light-dark(#light, #dark)` in `source`. */
function hexPairs(source: string): [string, Rgb, Rgb][] {
  return [...source.matchAll(/(--[a-z-]+):\s*light-dark\((#[0-9a-f]{6}),\s*(#[0-9a-f]{6})\)/g)].map(
    (match) => [
      match[1] as string,
      parseHex(match[2] ?? '') as Rgb,
      parseHex(match[3] ?? '') as Rgb,
    ],
  );
}

/** The contrast of any color whose luminance is `value` against `backing`. */
function contrastOfLuminance(value: number, backing: Rgb): number {
  const other = luminance(backing);
  return (Math.max(value, other) + 0.05) / (Math.min(value, other) + 0.05);
}

describe('colored words over a wallpaper', () => {
  const block = wallpaperBlock(css);
  const inks = hexPairs(block).filter(([name]) => !name.startsWith('--color-text-'));

  it('step up links, status colors, traffic arrows and the hand-colored words', () => {
    expect(inks.map(([name]) => name).sort()).toEqual(
      [
        '--color-danger',
        '--color-link',
        '--color-ok',
        '--color-traffic-down',
        '--color-traffic-up',
        '--color-warn',
        '--wallpaper-ink-claude',
        '--wallpaper-ink-slate',
      ].sort(),
    );
  });

  for (const [index, theme] of THEMES.entries()) {
    it(`keep AA wherever they sit in ${theme} mode`, () => {
      for (const [name, light, dark] of inks) {
        const color = index === 0 ? light : dark;
        for (const backing of backings(theme)) {
          expect(contrast(color, backing), name).toBeGreaterThanOrEqual(AA);
        }
      }
    });
  }

  it("hold the system accent's luminance where links keep AA", () => {
    const relative = css.slice(css.indexOf('@supports (color: color(from AccentColor'));
    const darkest = Number(/min\(1, ([\d.]+) \/ y\)/.exec(relative)?.[1]);
    const palest = Number(/max\(0, \(([\d.]+) - y\)/.exec(relative)?.[1]);
    expect(darkest).toBeGreaterThan(0);
    expect(palest).toBeGreaterThan(0);
    for (const backing of backings('light')) {
      expect(contrastOfLuminance(darkest, backing)).toBeGreaterThanOrEqual(AA);
    }
    for (const backing of backings('dark')) {
      expect(contrastOfLuminance(palest, backing)).toBeGreaterThanOrEqual(AA);
    }
  });

  for (const [index, theme] of THEMES.entries()) {
    it(`keep Claude's working color at the glyph contrast in ${theme} mode`, () => {
      const pair = hexPairs(wallpaperBlock(chatCss)).find(([name]) => name === '--cc-accent');
      expect(pair).toBeDefined();
      const color = (index === 0 ? pair?.[1] : pair?.[2]) as Rgb;
      for (const backing of backings(theme)) {
        expect(contrast(color, backing)).toBeGreaterThanOrEqual(GLYPH);
      }
    });
  }
});
