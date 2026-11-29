import { describe, expect, it } from 'vitest';
import pickerCss from '@/features/accounts/ColorPicker.module.css?raw';
import userCss from '@/features/membership/UserAvatar.module.css?raw';
import { COLORS } from '@/ipc/types';
import accountCss from './Avatar.module.css?raw';
import tokens from './tokens.css?raw';

/*
 * An avatar's initial is decoration: the name it stands for is always written beside it, or in
 * the accessible name of what holds it. So the bar is WCAG's 3:1 for large text and graphics,
 * not the 4.5:1 that text carrying meaning on its own needs. The initial stays white on every
 * account color, as the app has always drawn it; the colors whose fill falls short are taken a
 * little deeper in tokens.css (--hue-<name>-fill), and swatches show that same fill.
 */
const BAR = 3;

/** Where the top of a capital sits in the avatar: under the sheen, its background is lightest. */
const GLYPH_TOP = 0.3;

type Rgb = [number, number, number];
type Theme = 'light' | 'dark';

function hex(value: string): Rgb {
  return [1, 3, 5].map((at) => Number.parseInt(value.slice(at, at + 2), 16)) as Rgb;
}

/** The palette's own colors, which stay as they are. */
function palette(): Map<string, Record<Theme, Rgb>> {
  const colors = new Map<string, Record<Theme, Rgb>>();
  for (const [, name = '', light = '', dark = ''] of tokens.matchAll(
    /--hue-(\w+): light-dark\((#[0-9a-f]{6}), (#[0-9a-f]{6})\)/gi,
  )) {
    colors.set(name, { light: hex(light), dark: hex(dark) });
  }
  return colors;
}

/** Each fill: how much of the color is left once mixed with black, per appearance. */
function fills(): Map<string, Record<Theme, number>> {
  const shades = new Map<string, Record<Theme, number>>();
  for (const [, name = '', light = '', dark = ''] of tokens.matchAll(
    /--hue-(\w+)-fill: light-dark\(\s*color-mix\(in srgb, var\(--hue-\1\) (\d+)%, black\),\s*color-mix\(in srgb, var\(--hue-\1\) (\d+)%, black\)\s*\)/g,
  )) {
    shades.set(name, { light: Number(light) / 100, dark: Number(dark) / 100 });
  }
  return shades;
}

/** The white sheen over the fill: how strong it starts and where it has faded out. */
function sheen(css: string): { alpha: number; until: number } {
  const match =
    /linear-gradient\(180deg, rgba\(255, 255, 255, ([\d.]+)\), rgba\(255, 255, 255, 0\) (\d+)%\)/.exec(
      css,
    );
  if (!match) throw new Error('no sheen in the avatar stylesheet');
  return { alpha: Number(match[1]), until: Number(match[2]) / 100 };
}

function luminance(color: Rgb): number {
  const [r, g, b] = color.map((channel) => {
    const value = channel / 255;
    return value <= 0.04045 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4;
  }) as Rgb;
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

function againstWhite(color: Rgb): number {
  return 1.05 / (luminance(color) + 0.05);
}

/** The white initial's weakest contrast on each fill, under the sheen and clear of it. */
function weakest(css: string) {
  const colors = palette();
  const shades = fills();
  const { alpha, until } = sheen(css);
  const lift = alpha * Math.max(0, 1 - GLYPH_TOP / until);
  return COLORS.flatMap((color) =>
    (['light', 'dark'] as const).map((theme) => {
      const hue = colors.get(color)?.[theme];
      const shade = shades.get(color)?.[theme];
      if (!hue || shade === undefined) throw new Error(`--hue-${color} or its fill is missing`);
      const fill = hue.map((channel) => channel * shade) as Rgb;
      const lit = fill.map((channel) => channel + (255 - channel) * lift) as Rgb;
      return {
        avatar: `${color} ${theme}`,
        ratio: Math.min(againstWhite(fill), againstWhite(lit)),
      };
    }),
  );
}

describe('avatar initials', () => {
  it('stay white and read at 3:1 on every account fill, in both appearances', () => {
    expect(accountCss).toMatch(/color: #ffffff;/);
    for (const { avatar, ratio } of weakest(accountCss)) {
      expect(ratio, avatar).toBeGreaterThanOrEqual(BAR);
    }
  });

  it('stay white and read at 3:1 on the signed-in person, in both appearances', () => {
    expect(userCss).toMatch(/color: #ffffff;/);
    for (const { avatar, ratio } of weakest(userCss)) {
      expect(ratio, avatar).toBeGreaterThanOrEqual(BAR);
    }
  });

  it('paint avatars and color swatches with the same fill', () => {
    expect(accountCss).toMatch(/--_fill: var\(--hue-fill\)/);
    expect(userCss).toMatch(/var\(--hue-fill\)/);
    expect(pickerCss).toMatch(/background: var\(--hue-fill\)/);
  });

  it('has a fill for every color of the palette', () => {
    expect([...palette().keys()].sort()).toEqual([...COLORS].sort());
    expect([...fills().keys()].sort()).toEqual([...COLORS].sort());
  });
});
