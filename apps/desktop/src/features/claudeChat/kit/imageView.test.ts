import { describe, expect, it } from 'vitest';
import { imageFileName } from './imageBlobs';
import { clampView, clampZoom, fitZoom, isAtFit, stepZoom, wheelZoom, zoomAt } from './imageView';

const STAGE = { width: 1096, height: 696 };
const LARGE = { width: 2000, height: 1000 };
const SMALL = { width: 100, height: 100 };

describe('fitZoom', () => {
  it('shrinks a large image to show all of it, with room around', () => {
    expect(fitZoom(LARGE, STAGE)).toBe(0.5);
  });

  it('leaves a small image at its real size', () => {
    expect(fitZoom(SMALL, STAGE)).toBe(1);
  });

  it('survives an image with no size yet', () => {
    expect(fitZoom({ width: 0, height: 0 }, STAGE)).toBe(1);
  });
});

describe('clampZoom', () => {
  it('stays between fitting the window and eight times', () => {
    expect(clampZoom(0.01, LARGE, STAGE)).toBe(0.5);
    expect(clampZoom(100, LARGE, STAGE)).toBe(8);
    expect(clampZoom(2, LARGE, STAGE)).toBe(2);
  });
});

describe('clampView', () => {
  it('centers along a side that fits', () => {
    expect(clampView({ zoom: 0.5, x: 300, y: -300 }, LARGE, STAGE)).toEqual({
      zoom: 0.5,
      x: 0,
      y: 0,
    });
  });

  it('stops panning at the edge', () => {
    const view = clampView({ zoom: 1, x: 5000, y: -5000 }, LARGE, STAGE);
    expect(view.x).toBe((2000 - 1096) / 2);
    expect(view.y).toBe(-(1000 - 696) / 2);
  });
});

describe('zoomAt', () => {
  it('keeps the same spot of the image under the pointer', () => {
    const start = { zoom: 1, x: 0, y: 0 };
    const point = { x: 100, y: 50 };
    const next = zoomAt(start, 2, point, LARGE, STAGE);
    // The spot under the pointer, in image pixels, before and after.
    expect((point.x - start.x) / start.zoom).toBe((point.x - next.x) / next.zoom);
    expect((point.y - start.y) / start.zoom).toBe((point.y - next.y) / next.zoom);
  });

  it('stays within the limits', () => {
    expect(zoomAt({ zoom: 1, x: 0, y: 0 }, 50, { x: 0, y: 0 }, LARGE, STAGE).zoom).toBe(8);
    const back = zoomAt({ zoom: 2, x: 400, y: 100 }, 0.01, { x: 0, y: 0 }, LARGE, STAGE);
    expect(back).toEqual({ zoom: 0.5, x: 0, y: 0 });
  });
});

describe('stepZoom', () => {
  it('lands on round figures', () => {
    expect(stepZoom(1, 1)).toBe(1.5);
    expect(stepZoom(1, -1)).toBe(0.75);
    expect(stepZoom(0.63, 1)).toBe(0.75);
    expect(stepZoom(0.63, -1)).toBe(0.5);
  });

  it('runs out at the ends', () => {
    expect(stepZoom(8, 1)).toBe(8);
    expect(stepZoom(0.1, -1)).toBe(0);
  });
});

describe('wheelZoom', () => {
  it('goes in and out, faster for a pinch', () => {
    expect(wheelZoom(1, -100, false)).toBeGreaterThan(1);
    expect(wheelZoom(1, 100, false)).toBeLessThan(1);
    expect(wheelZoom(1, -10, true)).toBeGreaterThan(wheelZoom(1, -10, false));
  });
});

describe('isAtFit', () => {
  it('tells', () => {
    expect(isAtFit(0.5, LARGE, STAGE)).toBe(true);
    expect(isAtFit(1, LARGE, STAGE)).toBe(false);
  });
});

describe('imageFileName', () => {
  const when = new Date(2026, 10, 4, 9, 5, 7);

  it('names the file by its kind and the time', () => {
    expect(imageFileName('image/jpeg', when)).toBe('image-20261104-090507.jpg');
    expect(imageFileName('image/webp', when)).toBe('image-20261104-090507.webp');
  });

  it('falls back to png', () => {
    expect(imageFileName('', when)).toBe('image-20261104-090507.png');
  });
});
