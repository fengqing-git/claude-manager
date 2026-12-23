import { describe, expect, it } from 'vitest';
import { COLORS } from '@/ipc/types';
import tokens from '@/ui/tokens.css?raw';
import css from './ProjectRow.module.css?raw';

type Rgb = [number, number, number];

/** A color of the palette, light or dark. */
function token(name: string, theme: 'light' | 'dark'): Rgb {
  const pair = new RegExp(`--${name}: light-dark\\((#\\w{6}), (#\\w{6})\\)`).exec(tokens);
  const value = pair?.[theme === 'light' ? 1 : 2] ?? '';
  expect(value, name).toMatch(/^#/);
  return [1, 3, 5].map((at) => Number.parseInt(value.slice(at, at + 2), 16)) as Rgb;
}

/** The variable the folder's icon is drawn in for an account of this color. */
function folderOf(color: string): string {
  const own = `.project[data-current-folder][data-color="${color}"] {`;
  const start = css.indexOf(css.includes(own) ? own : '.project[data-current-folder] {');
  const value = /--folder: var\(--([\w-]+)\);/.exec(css.slice(start, css.indexOf('}', start)));
  return value?.[1] === 'hue' ? `hue-${color}` : (value?.[1] ?? '');
}

const apart = (one: Rgb, other: Rgb) => Math.hypot(...one.map((c, at) => c - (other[at] ?? 0)));

describe('the icon of the folder new conversations open in', () => {
  it('is told from the other folders’ in every account color, light and dark', () => {
    const share = Number(/color-mix\(in srgb, var\(--folder\) (\d+)%/.exec(css)?.[1]) / 100;
    for (const theme of ['light', 'dark'] as const) {
      const ink = token('color-text', theme);
      const others = token('color-text-tertiary', theme);
      for (const color of COLORS) {
        const folder = token(folderOf(color), theme);
        const drawn = folder.map((c, at) => c * share + (ink[at] ?? 0) * (1 - share)) as Rgb;
        expect(apart(drawn, others), `${color}, ${theme}`).toBeGreaterThan(50);
      }
    }
  });
});
