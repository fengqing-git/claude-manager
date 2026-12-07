import { afterEach, describe, expect, it, vi } from 'vitest';
import { Painter } from './painter';

afterEach(() => {
  vi.unstubAllGlobals();
});

/**
 * A painter on a canvas of `cssWidth` × `cssHeight` CSS pixels at `ratio`, with what its
 * resize observer and its resolution queries would report in hand.
 */
function setup(cssWidth: number, cssHeight: number, ratio: number) {
  let report: ResizeObserverCallback = () => {};
  const queries: { media: string; change: () => void }[] = [];
  vi.stubGlobal('devicePixelRatio', ratio);
  vi.stubGlobal(
    'ResizeObserver',
    class {
      constructor(callback: ResizeObserverCallback) {
        report = callback;
      }
      observe() {}
      unobserve() {}
      disconnect() {}
    },
  );
  vi.stubGlobal('matchMedia', (media: string) => ({
    media,
    addEventListener: (_type: string, change: () => void) => queries.push({ media, change }),
  }));
  const canvas = document.createElement('canvas');
  vi.spyOn(canvas, 'getBoundingClientRect').mockReturnValue({
    width: cssWidth,
    height: cssHeight,
  } as DOMRect);
  const ratios: number[] = [];
  const painter = new Painter(canvas, { draw: (_layers, drawn) => ratios.push(drawn) }, () => []);
  /** The observer's report of the canvas's size in device pixels. */
  const observe = (inlineSize: number, blockSize: number) =>
    report(
      [
        {
          contentRect: { width: cssWidth, height: cssHeight },
          devicePixelContentBoxSize: [{ inlineSize, blockSize }],
        } as unknown as ResizeObserverEntry,
      ],
      {} as ResizeObserver,
    );
  return { canvas, painter, ratios, queries, observe };
}

describe('Painter', () => {
  it('sizes the canvas in device pixels at a fractional scale and draws at its own ratio', () => {
    // A window 2504 × 1752 device pixels wide at 125 %.
    const { canvas, ratios, observe } = setup(2003.2, 1401.6, 1.25);
    expect([canvas.width, canvas.height]).toEqual([2504, 1752]);
    expect(ratios.at(-1)).toBeCloseTo(1.25, 12);
    // The device pixels the observer reports win over the estimate.
    observe(2503, 1752);
    expect([canvas.width, canvas.height]).toEqual([2503, 1752]);
    expect(ratios.at(-1)).toBe(2503 / 2003.2);
  });

  it('keeps a Mac canvas at its whole scale', () => {
    const { canvas, ratios, observe } = setup(1440, 900, 2);
    observe(2880, 1800);
    expect([canvas.width, canvas.height]).toEqual([2880, 1800]);
    expect(ratios.at(-1)).toBe(2);
  });

  it('resizes and redraws the canvas at once on a screen of another scale', () => {
    const { canvas, ratios, queries, observe } = setup(2003.2, 1401.6, 1.25);
    observe(2504, 1752);
    expect(queries.at(-1)?.media).toBe('(resolution: 1.25dppx)');
    const drawn = ratios.length;

    vi.stubGlobal('devicePixelRatio', 1.5);
    queries.at(-1)?.change();
    expect([canvas.width, canvas.height]).toEqual([3005, 2102]);
    expect(ratios).toHaveLength(drawn + 1);
    expect(ratios.at(-1)).toBe(3005 / 2003.2);
    // It listens for the next change, from this scale.
    expect(queries.at(-1)?.media).toBe('(resolution: 1.5dppx)');

    observe(3005, 2102);
    expect([canvas.width, canvas.height]).toEqual([3005, 2102]);
    expect(ratios).toHaveLength(drawn + 2);
  });

  it('keeps what the observer measured at a new scale when the query reports it later', () => {
    const { canvas, ratios, queries, observe } = setup(2003.2, 1401.6, 1.25);
    observe(2504, 1752);
    vi.stubGlobal('devicePixelRatio', 1.5);
    // 2003.2 × 1.5 = 3004.8 would round to 3005; the canvas covers 3004 device pixels.
    observe(3004, 2102);
    queries.at(-1)?.change();
    expect([canvas.width, canvas.height]).toEqual([3004, 2102]);
    expect(ratios.at(-1)).toBe(3004 / 2003.2);
    expect(queries.at(-1)?.media).toBe('(resolution: 1.5dppx)');
  });
});
