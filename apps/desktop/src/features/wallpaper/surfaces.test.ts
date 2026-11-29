import { describe, expect, it } from 'vitest';
import type { ResolvedTheme } from '@/lib/useResolvedTheme';
import { seeThroughTheme, terminalTheme } from '../terminal/theme';
import {
  PALETTES,
  panelSurfaces,
  parseHex,
  TERMINAL_RATIO,
  terminalSurface,
  worstPixel,
} from './surfaces';
import { contrast, over, type Rgb, type Tones, UNKNOWN_TONES } from './tones';
import css from './wallpaper.css?raw';

const AA = 4.5;
const THEMES: ResolvedTheme[] = ['light', 'dark'];
const PICTURES: Record<string, Tones> = {
  unknown: UNKNOWN_TONES,
  'white sun on a night sky': { brightest: [255, 250, 240], darkest: [18, 12, 38] },
  'pastel day': { brightest: [255, 255, 255], darkest: [29, 43, 58] },
  'mid grey': { brightest: [140, 140, 140], darkest: [110, 110, 110] },
  'saturated colors': { brightest: [255, 230, 0], darkest: [40, 0, 90] },
};
const DIMS = [0, 15, 30, 50, 80];

/** What the faintest text sits on in each region of the window, over the worst pixel. */
function regions(theme: ResolvedTheme, dim: number, tones: Tones) {
  const palette = PALETTES[theme];
  const surfaces = panelSurfaces(theme, dim, tones);
  const picture = worstPixel(theme, dim, tones);
  const sidebar = over(palette.sidebar, surfaces.sidebar, picture);
  const content = over(palette.content, surfaces.content, sidebar);
  return { surfaces, sidebar, content, card: surfaces.underCard };
}

describe('panel surfaces', () => {
  for (const theme of THEMES) {
    for (const [name, tones] of Object.entries(PICTURES)) {
      it(`keep the faintest text at AA over a ${name} picture in ${theme} mode`, () => {
        for (const dim of DIMS) {
          const { surfaces, sidebar, content, card } = regions(theme, dim, tones);
          const text = PALETTES[theme].text;
          for (const backdrop of [sidebar, content, card]) {
            expect(contrast(text, backdrop), `dim ${dim}`).toBeGreaterThanOrEqual(AA);
          }
          const { floor } = PALETTES[theme];
          expect(surfaces.sidebar).toBeGreaterThanOrEqual(floor.sidebar);
          expect(surfaces.content).toBeGreaterThanOrEqual(floor.content);
          expect(surfaces.card).toBe(floor.card);
        }
      });
    }
  }

  it('let more of a calm picture through than of a harsh one', () => {
    const calm = panelSurfaces('dark', 30, PICTURES['mid grey'] as Tones);
    const harsh = panelSurfaces('dark', 30, PICTURES['white sun on a night sky'] as Tones);
    expect(calm.sidebar).toBeLessThan(harsh.sidebar);
  });

  it('thin out as the dim deepens, which already keeps the picture away from the text', () => {
    for (const theme of THEMES) {
      const tones = PICTURES['saturated colors'] as Tones;
      const covers = DIMS.map((dim) => panelSurfaces(theme, dim, tones).sidebar);
      for (let index = 1; index < covers.length; index += 1) {
        expect(covers[index]).toBeLessThanOrEqual(covers[index - 1] as number);
      }
    }
  });
});

describe('terminal surface', () => {
  for (const theme of THEMES) {
    it(`keeps the terminal's own text at AAA in ${theme} mode, its theme either way`, () => {
      for (const terminal of THEMES) {
        const colors = terminalTheme(terminal, theme);
        const background = parseHex(colors.background ?? '') as Rgb;
        const foreground = parseHex(colors.foreground ?? '') as Rgb;
        for (const tones of Object.values(PICTURES)) {
          for (const dim of DIMS) {
            const { underCard } = panelSurfaces(theme, dim, tones);
            const { cover, backdrop } = terminalSurface(background, foreground, underCard);
            expect(cover).toBeGreaterThan(0);
            expect(contrast(foreground, backdrop)).toBeGreaterThanOrEqual(TERMINAL_RATIO - 0.01);
            expect(backdrop).toEqual(over(background, cover, underCard));
          }
        }
      }
    });
  }

  it('turns a theme see-through while naming the color behind its text', () => {
    const theme = terminalTheme('dark', 'dark');
    const clear = seeThroughTheme(theme, '#3a3a3e');
    expect(clear.background).toBe('#3a3a3e00');
    expect(clear.foreground).toBe(theme.foreground);
    expect(clear.cursorAccent).toBe(theme.cursorAccent);
    expect(theme.background).toBe('#1e1e20');
  });
});

describe('wallpaper.css', () => {
  const rgb = ([red, green, blue]: Rgb) => `rgb(${red} ${green} ${blue})`;
  const lightDark = (name: string) => {
    const match = new RegExp(`${name}:\\s*light-dark\\(([^)]*\\)),\\s*([^)]*\\))\\)`).exec(css);
    return match ? [match[1], match[2]] : null;
  };

  it('tints with the colors the surfaces are measured with', () => {
    for (const [name, key] of [
      ['--wallpaper-tint-sidebar', 'sidebar'],
      ['--wallpaper-tint-content', 'content'],
      ['--wallpaper-tint-card', 'card'],
      ['--wallpaper-veil', 'veil'],
    ] as const) {
      expect(lightDark(name), name).toEqual([rgb(PALETTES.light[key]), rgb(PALETTES.dark[key])]);
    }
  });

  it('shows the faintest text in the color the surfaces are measured with', () => {
    const match = /--color-text-tertiary:\s*light-dark\((#[0-9a-f]{6}),\s*(#[0-9a-f]{6})\)/.exec(
      css,
    );
    expect(match).not.toBeNull();
    expect(parseHex(match?.[1] ?? '')).toEqual(PALETTES.light.text);
    expect(parseHex(match?.[2] ?? '')).toEqual(PALETTES.dark.text);
  });
});

describe('parseHex', () => {
  it('reads short, long and alpha forms and nothing else', () => {
    expect(parseHex('#fff')).toEqual([255, 255, 255]);
    expect(parseHex('#1e1e20')).toEqual([30, 30, 32]);
    expect(parseHex('#1e1e2080')).toEqual([30, 30, 32]);
    expect(parseHex('rgb(1 2 3)')).toBeNull();
    expect(parseHex('#12345')).toBeNull();
  });
});
