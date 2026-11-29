import { describe, expect, it } from 'vitest';
import { contrast, coverFor, hex, legible, luminance, over, tonesOf, UNKNOWN_TONES } from './tones';

describe('color math', () => {
  it('measures luminance and contrast as WCAG 2 does', () => {
    expect(luminance([255, 255, 255])).toBeCloseTo(1);
    expect(luminance([0, 0, 0])).toBe(0);
    expect(contrast([255, 255, 255], [0, 0, 0])).toBeCloseTo(21);
    expect(contrast([0, 0, 0], [255, 255, 255])).toBeCloseTo(21);
    // The well-known AA edge: #767676 on white.
    expect(contrast([0x76, 0x76, 0x76], [255, 255, 255])).toBeCloseTo(4.54, 2);
  });

  it('composites in sRGB, as browsers do', () => {
    expect(over([255, 255, 255], 0.5, [0, 0, 0])).toEqual([127.5, 127.5, 127.5]);
    expect(over([10, 20, 30], 1, [200, 200, 200])).toEqual([10, 20, 30]);
    expect(over([10, 20, 30], 0, [200, 200, 200])).toEqual([200, 200, 200]);
    expect(hex([255, 127.5, 0])).toBe('#ff8000');
    expect(hex([-3, 300, 16])).toBe('#00ff10');
  });

  it('finds the thinnest fill that keeps text legible', () => {
    const text = [29, 29, 31] as const;
    const white = [255, 255, 255] as const;
    const black = [0, 0, 0] as const;
    // Already legible: no fill is needed.
    expect(coverFor(text, white, white, 4.5)).toBe(0);
    // Not even a solid fill helps.
    expect(coverFor(text, black, black, 4.5)).toBe(1);
    const cover = coverFor(text, white, black, 4.5);
    expect(cover).toBeGreaterThan(0);
    expect(cover).toBeLessThan(1);
    expect(contrast(text, over(white, cover, black))).toBeGreaterThanOrEqual(4.5);
    expect(contrast(text, over(white, cover - 0.01, black))).toBeLessThan(4.5);
  });
});

describe('tonesOf', () => {
  it('picks the brightest and darkest pixels and skips transparent ones', () => {
    const pixels = new Uint8ClampedArray([
      ...[120, 60, 200, 255],
      ...[250, 240, 230, 255],
      ...[255, 255, 255, 0],
      ...[5, 10, 40, 255],
      ...[0, 0, 0, 0],
    ]);
    expect(tonesOf(pixels)).toEqual({ brightest: [250, 240, 230], darkest: [5, 10, 40] });
  });

  it('assumes the worst when there is nothing to measure', () => {
    expect(tonesOf(new Uint8ClampedArray())).toBe(UNKNOWN_TONES);
    expect(tonesOf(new Uint8ClampedArray([1, 2, 3, 0]))).toBe(UNKNOWN_TONES);
  });
});

describe('legible', () => {
  it('leaves a color that already reads alone', () => {
    expect(legible([236, 236, 239], [30, 30, 32], 4.5)).toEqual([236, 236, 239]);
  });

  it('steps a color toward white or black, whichever reads better, until it reaches the ratio', () => {
    const onDark = legible([142, 142, 147], [70, 66, 70], 4.5);
    expect(contrast(onDark, [70, 66, 70])).toBeGreaterThanOrEqual(4.5);
    expect(luminance(onDark)).toBeGreaterThan(luminance([142, 142, 147]));
    const onLight = legible([142, 142, 147], [230, 226, 220], 4.5);
    expect(contrast(onLight, [230, 226, 220])).toBeGreaterThanOrEqual(4.5);
    expect(luminance(onLight)).toBeLessThan(luminance([142, 142, 147]));
  });
});
