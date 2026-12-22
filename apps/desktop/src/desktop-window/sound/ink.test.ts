import { describe, expect, it } from 'vitest';
import { type Ink, inkOver } from './ink';

const SPAN = { right: 9, width: 28 };

/** One row of `width` pixels in one colour. */
function row(width: number, [red, green, blue]: [number, number, number]): Uint8Array {
  const pixels = new Uint8Array(4 * width);
  for (let column = 0; column < width; column++) {
    pixels.set([blue, green, red, 255], 4 * column);
  }
  return pixels;
}

describe('inkOver', () => {
  it.each<[string, [number, number, number], Ink]>([
    ['Chrome’s light tab strip', [211, 227, 253], 'dark'],
    ['Chrome’s dark tab strip', [31, 32, 32], 'light'],
    ['white', [255, 255, 255], 'dark'],
    ['black', [0, 0, 0], 'light'],
    ['a strong red', [200, 20, 20], 'light'],
    ['a yellow', [250, 210, 60], 'dark'],
  ])('stands out from %s', (_, color, ink) => {
    const rect = { x: 0, y: 0, width: 800 };
    expect(inkOver({ width: 800, scale: 2 }, rect, row(800, color), SPAN)).toBe(ink);
  });

  it('looks only at what is under the button, at any scale', () => {
    // 37 to 9 logical pixels from the right end, at 125 %: columns 753 to 788 of 800.
    const pixels = row(800, [255, 255, 255]);
    pixels.set(row(36, [0, 0, 0]), 4 * 753);
    expect(inkOver({ width: 800, scale: 1.25 }, { x: 0, y: 0, width: 800 }, pixels, SPAN)).toBe(
      'light',
    );
  });

  it('says nothing where the new pixels are not under it', () => {
    const frame = { width: 800, scale: 1 };
    const white = row(700, [255, 255, 255]);
    expect(inkOver(frame, { x: 0, y: 0, width: 700 }, white, SPAN)).toBeNull();
    expect(inkOver(frame, { x: 100, y: 1, width: 700 }, white, SPAN)).toBeNull();
    expect(inkOver(frame, { x: 100, y: 0, width: 700 }, white, SPAN)).toBe('dark');
  });
});
