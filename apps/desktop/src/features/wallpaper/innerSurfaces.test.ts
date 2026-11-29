import { describe, expect, it } from 'vitest';
import chatCss from '@/features/claudeChat/chatTheme.css?raw';
import type { ResolvedTheme } from '@/lib/useResolvedTheme';
import cardCss from '@/ui/Card.module.css?raw';
import listCss from '@/ui/List.module.css?raw';
import groupCss from '@/ui/SettingsGroup.module.css?raw';
import { FROST, INSET, PALETTES, panelSurfaces, parseHex, type Tint } from './surfaces';
import { contrast, over, type Rgb, type Tones, UNKNOWN_TONES } from './tones';
import css from './wallpaper.css?raw';

/** The shared panes a page is made of. */
const PANES = { list: listCss, card: cardCss, group: groupCss };

const AA = 4.5;
const THEMES: ResolvedTheme[] = ['light', 'dark'];
const PICTURES: Tones[] = [
  UNKNOWN_TONES,
  { brightest: [255, 250, 240], darkest: [18, 12, 38] },
  { brightest: [140, 140, 140], darkest: [110, 110, 110] },
  { brightest: [255, 230, 0], darkest: [40, 0, 90] },
];
const DIMS = [0, 30, 80];

/** Every worst-pixel backing a card's content can have, over every picture and dim. */
function cards(theme: ResolvedTheme): Rgb[] {
  return PICTURES.flatMap((tones) => DIMS.map((dim) => panelSurfaces(theme, dim, tones).underCard));
}

const on = (tint: Tint, under: Rgb) => over(tint.color, tint.alpha, under);

/** The block of declarations that applies while a wallpaper shows. */
function wallpaperBlock(source: string): string {
  const start = source.indexOf(':root[data-wallpaper] {');
  expect(start).toBeGreaterThanOrEqual(0);
  return source.slice(start, source.indexOf('\n}', start));
}

/** `--name: light-dark(<light>, <dark>)` in `source`, as its two halves. */
function lightDark(source: string, name: string): [string, string] {
  const match = new RegExp(
    `${name}:\\s*light-dark\\(((?:[^(),]|\\([^)]*\\))+),\\s*((?:[^(),]|\\([^)]*\\))+)\\)`,
  ).exec(source);
  expect(match, name).not.toBeNull();
  return [match?.[1]?.trim() ?? '', match?.[2]?.trim() ?? ''];
}

function tintOf(value: string): Tint {
  const parts = /^rgba?\((\d+)[ ,]+(\d+)[ ,]+(\d+)\s*[/,]\s*([\d.]+)\)$/.exec(value);
  expect(parts, value).not.toBeNull();
  return {
    color: [Number(parts?.[1]), Number(parts?.[2]), Number(parts?.[3])],
    alpha: Number(parts?.[4]),
  };
}

describe('blocks inside a card over a wallpaper', () => {
  it('tint with the colors they are measured with', () => {
    const [light, dark] = lightDark(wallpaperBlock(css), '--color-surface-inset');
    expect(tintOf(light)).toEqual(INSET.light);
    expect(tintOf(dark)).toEqual(INSET.dark);
    const [frostLight, frostDark] = lightDark(wallpaperBlock(css), '--wallpaper-frost');
    expect(tintOf(frostLight)).toEqual(FROST.light);
    expect(tintOf(frostDark)).toEqual(FROST.dark);
  });

  for (const theme of THEMES) {
    it(`keep the faintest text at AA in ${theme} mode`, () => {
      const text = PALETTES[theme].text;
      for (const card of cards(theme)) {
        expect(contrast(text, on(INSET[theme], card))).toBeGreaterThanOrEqual(AA);
        expect(contrast(text, on(FROST[theme], card))).toBeGreaterThanOrEqual(AA);
      }
    });
  }
});

describe('panes on a page over a wallpaper', () => {
  it('are all the card whose text the surfaces measure: lists, cards and settings groups alike', () => {
    expect(wallpaperBlock(css)).toMatch(/--color-surface-pane:\s*var\(--color-surface-glass\);/);
    for (const [name, source] of Object.entries(PANES)) {
      expect(source, name).toMatch(
        /background: (var\(--group-fill, )?var\(--color-surface-(pane|glass)\)\)?;/,
      );
    }
  });
});

describe('code over a wallpaper', () => {
  const chat = wallpaperBlock(chatCss);
  const syntax = [...chat.matchAll(/(--cc-syntax-[a-z]+):/g)].map((match) => match[1] as string);

  it('steps up every syntax color', () => {
    expect(syntax.sort()).toEqual(
      ['attr', 'comment', 'keyword', 'meta', 'number', 'string', 'title', 'type'].map(
        (name) => `--cc-syntax-${name}`,
      ),
    );
  });

  for (const [index, theme] of THEMES.entries()) {
    it(`keeps syntax colors at AA on a code block in ${theme} mode`, () => {
      for (const name of syntax) {
        const color = parseHex(lightDark(chat, name)[index] ?? '') as Rgb;
        for (const card of cards(theme)) {
          expect(contrast(color, on(INSET[theme], card)), name).toBeGreaterThanOrEqual(AA);
        }
      }
    });

    it(`keeps a diff's marks at AA on its colored lines in ${theme} mode`, () => {
      for (const [line, mark] of [
        ['--cc-diff-line-add', '--cc-diff-no-add'],
        ['--cc-diff-line-del', '--cc-diff-no-del'],
      ] as const) {
        const tint = tintOf(lightDark(chat, line)[index] ?? '');
        const color = parseHex(lightDark(chatCss, mark)[index] ?? '') as Rgb;
        for (const card of cards(theme)) {
          const backing = on(tint, on(FROST[theme], card));
          expect(contrast(color, backing), mark).toBeGreaterThanOrEqual(AA);
        }
      }
    });
  }
});
