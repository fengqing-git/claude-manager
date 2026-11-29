import { describe, expect, it } from 'vitest';
import { sparklinePaths, trailingAverage, withoutLeadingZeros } from './sparkline';

/** The y of every point the path passes through. */
function heights(path: string): number[] {
  const start = /^M[\d.]+ ([\d.]+)/.exec(path);
  const ends = [...path.matchAll(/C[\d. ]+? ([\d.]+)(?=C|$|L)/g)].map((match) => Number(match[1]));
  return [Number(start?.[1]), ...ends];
}

describe('withoutLeadingZeros', () => {
  it('starts at the first activity', () => {
    expect(withoutLeadingZeros([0, 0, 0, 0, 5, 0, 7], 2)).toEqual([5, 0, 7]);
  });

  it('keeps enough to draw a shape', () => {
    expect(withoutLeadingZeros([0, 0, 0, 0, 5], 3)).toEqual([0, 0, 5]);
  });

  it('keeps what it has when there is less than that', () => {
    expect(withoutLeadingZeros([0, 5], 3)).toEqual([0, 5]);
  });

  it('copes with all zeros and with nothing', () => {
    expect(withoutLeadingZeros([0, 0, 0], 2)).toEqual([0, 0]);
    expect(withoutLeadingZeros([], 2)).toEqual([]);
  });
});

describe('trailingAverage', () => {
  it('averages each value with the ones before it', () => {
    expect(trailingAverage([4, 0, 0, 8], 2)).toEqual([4, 2, 0, 4]);
  });

  it('leaves what is drawn alone when a new value comes', () => {
    const before = trailingAverage([9, 1, 5], 3);
    expect(trailingAverage([9, 1, 5, 100], 3).slice(0, 3)).toEqual(before);
  });

  it('copes with nothing', () => {
    expect(trailingAverage([], 3)).toEqual([]);
  });
});

describe('sparklinePaths', () => {
  it('lies flat along the bottom with nothing moving', () => {
    const { line } = sparklinePaths([0, 0, 0], 3, 100, 16);
    expect(new Set(heights(line))).toEqual(new Set([15]));
  });

  it('keeps a keep-alive small rather than filling the box', () => {
    const { line } = sparklinePaths([0, 100], 2, 100, 16);
    expect(heights(line).at(-1)).toBeGreaterThan(12);
  });

  it('reaches the top with the largest value', () => {
    const { line } = sparklinePaths([0, 2_000_000, 0], 3, 100, 16);
    expect(heights(line)[1]).toBe(1);
  });

  it('puts the newest value at the right edge, however few there are', () => {
    const { line } = sparklinePaths([500_000], 4, 100, 16);
    const points = heights(line);
    expect(points).toHaveLength(4);
    expect(points.slice(0, 3)).toEqual([15, 15, 15]);
    expect(points[3]).toBe(1);
    expect(line.endsWith(' 100 1')).toBe(true);
  });

  it('drops what no longer fits', () => {
    const { line } = sparklinePaths([9_000_000, 0, 0], 2, 100, 16);
    expect(new Set(heights(line))).toEqual(new Set([15]));
  });

  it('never leaves the box, even around a sharp peak', () => {
    const { line } = sparklinePaths([0, 0, 5_000_000, 0, 0], 5, 100, 16);
    const numbers = [...line.matchAll(/-?\d+(?:\.\d+)?/g)].map((match) => Number(match[0]));
    expect(Math.min(...numbers)).toBeGreaterThanOrEqual(0);
    expect(Math.max(...numbers)).toBeLessThanOrEqual(100);
    expect(line).not.toContain('-');
  });

  it('closes the area along the bottom', () => {
    expect(sparklinePaths([1, 2], 2, 100, 16).area.endsWith('L100 16L0 16Z')).toBe(true);
  });

  it('copes with one point and with none', () => {
    expect(sparklinePaths([], 0, 100, 16)).toEqual({ line: '', area: '' });
    expect(sparklinePaths([5], 1, 100, 16).line.startsWith('M0 ')).toBe(true);
  });

  it('draws a level against a fixed top in straight proportion, held inside the box', () => {
    const half = sparklinePaths([50, 50], 2, 100, 18, { top: 100, isLinear: true });
    // Half of the 16 usable pixels above the 1px stroke margin: y = 18 - 1 - 8.
    expect(half.line.startsWith('M0 9')).toBe(true);
    const over = sparklinePaths([300, 300], 2, 100, 18, { top: 100, isLinear: true });
    expect(over.line.startsWith('M0 1')).toBe(true);
  });
});
