import { describe, expect, it } from 'vitest';
import { panelSurfaces, parseHex, terminalSurface } from '@/features/wallpaper/surfaces';
import { contrast, over, type Rgb, UNKNOWN_TONES } from '@/features/wallpaper/tones';
import { type CellLook, liftAlpha, liftedCell, paletteColor } from './cellBackgrounds';
import { terminalTheme } from './theme';

function parseCss(value: string): { color: Rgb; alpha: number } {
  if (value === 'transparent') return { color: [0, 0, 0], alpha: 0 };
  const parts = /^rgb\((\d+) (\d+) (\d+)(?: \/ ([\d.]+))?\)$/.exec(value);
  if (!parts) throw new Error(`unexpected color ${value}`);
  const color: Rgb = [Number(parts[1]), Number(parts[2]), Number(parts[3])];
  return { color, alpha: parts[4] === undefined ? 1 : Number(parts[4]) };
}

/** Claude Code's own panels in its dark and light themes, and its diff lines. */
const PANELS: Record<'dark' | 'light', Rgb[]> = {
  dark: [
    [55, 55, 55],
    [65, 60, 65],
    [34, 92, 43],
    [122, 41, 54],
    [38, 38, 38],
  ],
  light: [
    [240, 240, 240],
    [250, 245, 250],
    [105, 219, 124],
    [255, 168, 180],
    [220, 220, 220],
  ],
};

function lookFor(theme: 'dark' | 'light'): CellLook & { text: Rgb } {
  const colors = terminalTheme(theme, theme);
  const base = parseHex(colors.background ?? '') as Rgb;
  const text = parseHex(colors.foreground ?? '') as Rgb;
  const { underCard } = panelSurfaces(theme, 30, UNKNOWN_TONES);
  const { backdrop } = terminalSurface(base, text, underCard);
  return { base, backdrop, ratio: 4.5, text };
}

describe('liftAlpha', () => {
  it('finds the least tint that paints the color over the base', () => {
    expect(liftAlpha([30, 30, 32], [30, 30, 32])).toBe(0);
    expect(liftAlpha([55, 55, 55], [30, 30, 32])).toBeCloseTo(25 / 225, 5);
    expect(liftAlpha([240, 240, 240], [255, 255, 255])).toBeCloseTo(15 / 255, 5);
    expect(liftAlpha([0, 0, 0], [255, 255, 255])).toBe(1);
  });
});

describe('liftedCell', () => {
  for (const theme of ['dark', 'light'] as const) {
    it(`keeps each ${theme} panel's color over the theme's background`, () => {
      const look = lookFor(theme);
      for (const panel of PANELS[theme]) {
        const { color, alpha } = parseCss(liftedCell(panel, look.text, look).background);
        expect(alpha).toBeLessThan(1);
        const painted = over(color, alpha, look.base);
        for (const index of [0, 1, 2] as const) {
          expect(Math.abs((painted[index] as number) - (panel[index] as number))).toBeLessThan(1.5);
        }
      }
    });

    it(`keeps text on ${theme} panels at the terminal's contrast on the worst pixel`, () => {
      const look = lookFor(theme);
      const inks: Rgb[] = [
        look.text,
        [165, 165, 168],
        [142, 142, 147],
        [95, 210, 124],
        [26, 122, 51],
      ];
      for (const panel of PANELS[theme]) {
        for (const ink of inks) {
          if (contrast(ink, panel) < look.ratio) continue;
          const cell = liftedCell(panel, ink, look);
          const { color, alpha } = parseCss(cell.background);
          const backing = over(color, alpha, look.backdrop);
          expect(contrast(cell.text ?? ink, backing)).toBeGreaterThanOrEqual(look.ratio - 0.05);
        }
      }
    });
  }

  it('gives a whole row one tint, stepping up the text rather than the box', () => {
    const look = lookFor('dark');
    const box: Rgb = [55, 55, 55];
    const plain = liftedCell(box, look.text, look);
    const grey = liftedCell(box, [165, 165, 168], look);
    expect(grey.background).toBe(plain.background);
    expect(grey.text).not.toBeNull();
  });

  it('falls back to the solid color only where no text color can read on the tint', () => {
    const look: CellLook = { base: [30, 30, 32], backdrop: [50, 50, 50], ratio: 7 };
    const cell = liftedCell([120, 120, 120], [236, 236, 239], look);
    expect(cell).toEqual({ background: 'rgb(120 120 120)', text: null });
  });

  it('clears a background that only repeats the theme', () => {
    const look = lookFor('dark');
    expect(liftedCell(look.base, look.text, look).background).toBe('transparent');
  });
});

describe('paletteColor', () => {
  it("reads the theme's sixteen and the standard cube and greys", () => {
    const theme = terminalTheme('dark', 'dark');
    expect(paletteColor(8, theme)).toEqual(parseHex(theme.brightBlack ?? ''));
    expect(paletteColor(16, theme)).toEqual([0, 0, 0]);
    expect(paletteColor(196, theme)).toEqual([255, 0, 0]);
    expect(paletteColor(244, theme)).toEqual([128, 128, 128]);
    expect(paletteColor(256, theme)).toBeNull();
  });
});
