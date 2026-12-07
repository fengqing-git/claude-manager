import { describe, expect, it } from 'vitest';
import { isDrawnForCanvas, type Layer, placeLayer } from './renderer';

/**
 * What the renderers drew before fractional scales: the logical rectangle times `ratio`, from
 * the whole buffer (its first row for a band).
 */
function scaled(layer: Layer, size: { width: number; height: number }, ratio: number) {
  return {
    x: layer.x * ratio,
    y: layer.y * ratio,
    width: (size.width / layer.scale) * ratio,
    height: (layer.band ?? size.height / layer.scale) * ratio,
    source: { width: size.width, height: layer.band === undefined ? size.height : 1 },
  };
}

/** A toplevel of 1001 × 701 logical pixels at 125 %, its buffer rounded up as Linux sizes it. */
const at125 = { width: 1252, height: 877 };

describe('placeLayer', () => {
  // 1001 × 701 logical pixels from logical (n, n): the device pixels nearest each edge.
  it.each([
    [0, 0, 1251, 876],
    [1, 1, 1252, 877],
    [2, 3, 1251, 876],
    [37, 46, 1252, 877],
    [38, 48, 1251, 876],
    [39, 49, 1251, 876],
    [-4, -5, 1251, 876],
  ])('puts logical %s at device pixel %s, pixel for pixel at 1.25', (logical, device, width, height) => {
    expect(placeLayer({ id: 2, x: logical, y: logical, scale: 1.25 }, at125, 1.25, 1252)).toEqual({
      x: device,
      y: device,
      width,
      height,
      source: { width, height },
      isPixelExact: true,
    });
  });

  it('meets the surface beside and below without overlap or gap (201 logical at 1.25)', () => {
    // 201 × 33 logical pixels are 251.25 × 41.25, which Linux rounds up to a 252 × 42 buffer.
    const popup = placeLayer({ id: 2, x: 0, y: 0, scale: 1.25 }, { width: 252, height: 42 }, 1.25, 2000);
    const beside = placeLayer({ id: 3, x: 201, y: 0, scale: 1.25 }, at125, 1.25, 2000);
    const below = placeLayer({ id: 4, x: 0, y: 33, scale: 1.25 }, at125, 1.25, 2000);
    expect(popup).toEqual({
      x: 0,
      y: 0,
      width: 251,
      height: 41,
      source: { width: 251, height: 41 },
      isPixelExact: true,
    });
    expect(beside.x).toBe(popup.x + popup.width);
    expect(below.y).toBe(popup.y + popup.height);
  });

  it('tiles any surfaces side by side at 1.25, never drawing past a buffer', () => {
    for (let x = -3; x < 12; x++) {
      for (let width = 1; width < 240; width++) {
        const buffer = Math.ceil(width * 1.25);
        const size = { width: buffer, height: buffer };
        const place = placeLayer({ id: 2, x, y: x, scale: 1.25 }, size, 1.25, 2000);
        const next = placeLayer({ id: 3, x: x + width, y: x + width, scale: 1.25 }, size, 1.25, 2000);
        expect([place.x + place.width, place.y + place.height]).toEqual([next.x, next.y]);
        expect(place.source.width).toBeLessThanOrEqual(buffer);
        expect(place.source.width).toBeGreaterThanOrEqual(buffer - 1);
      }
    }
  });

  it('still takes a ratio rounded to whole device pixels (1251 / 1001) as 1.25', () => {
    expect(placeLayer({ id: 2, x: 37, y: 9, scale: 1.25 }, at125, 1251 / 1001, 1251)).toEqual({
      x: 46,
      y: 11,
      width: 1252,
      height: 877,
      source: { width: 1252, height: 877 },
      isPixelExact: true,
    });
  });

  it('stretches a band to whole device pixels, ending where the toplevel starts', () => {
    const band = placeLayer({ id: 1, x: 0, y: 0, scale: 1.25, band: 29 }, at125, 1.25, 1252);
    const toplevel = placeLayer({ id: 1, x: 0, y: 29, scale: 1.25 }, at125, 1.25, 1252);
    expect(band).toEqual({
      x: 0,
      y: 0,
      width: 1251,
      height: 36,
      source: { width: 1251, height: 1 },
      isPixelExact: true,
    });
    expect(toplevel.y).toBe(36);
    expect(toplevel.width).toBe(band.width);
  });

  it.each([
    ['a toplevel', { id: 1, x: 0, y: 28, scale: 2 }],
    ['a popup', { id: 2, x: 37, y: 65, scale: 2 }],
    ['the title strip', { id: 1, x: 0, y: 0, scale: 2, band: 28 }],
    ['a toplevel on a screen of scale 1', { id: 1, x: 0, y: 28, scale: 1 }],
  ])('places %s on a Mac exactly as before', (_, layer: Layer) => {
    const size = { width: 2002, height: 1402 };
    expect(placeLayer(layer, size, layer.scale, 2002)).toEqual({
      ...scaled(layer, size, layer.scale),
      isPixelExact: true,
    });
  });

  it.each([
    ['Linux from before fractional scales, at 2 on a 125 % screen', 2, 1.25],
    ['a Mac window just moved to a screen of scale 1', 2, 1],
    ['the old buffer after Windows went from 125 % to 150 %', 1.25, 1.5],
  ])('scales %s smoothly, as before', (_, scale, ratio) => {
    const layer = { id: 2, x: 37, y: 9, scale };
    expect(placeLayer(layer, at125, ratio, 2560)).toEqual({
      ...scaled(layer, at125, ratio),
      isPixelExact: false,
    });
  });
});

describe('isDrawnForCanvas', () => {
  it('takes the scale the canvas has, up to its rounding to device pixels', () => {
    expect(isDrawnForCanvas(1.25, 1.25, 2560)).toBe(true);
    expect(isDrawnForCanvas(1.25, 1251 / 1001, 1251)).toBe(true);
    expect(isDrawnForCanvas(1.25, 1.2498, 1251)).toBe(true);
    expect(isDrawnForCanvas(140 / 120, 1168 / 1001, 1168)).toBe(true);
    expect(isDrawnForCanvas(2, 2, 2880)).toBe(true);
    expect(isDrawnForCanvas(1, 1, 1440)).toBe(true);
  });

  it('refuses a scale that would put pixels more than one off across the canvas', () => {
    expect(isDrawnForCanvas(2, 1.25, 2560)).toBe(false);
    expect(isDrawnForCanvas(2, 1, 1440)).toBe(false);
    // A custom 109 dpi screen (1.1354…) that Linux renders at the nearest 120th, 1.1333…:
    // 4.7 device pixels off across a window 2000 logical pixels wide, under one across 400.
    expect(isDrawnForCanvas(136 / 120, 109 / 96, 2271)).toBe(false);
    expect(isDrawnForCanvas(136 / 120, 109 / 96, 454)).toBe(true);
  });
});
