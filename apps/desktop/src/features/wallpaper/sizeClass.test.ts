import { describe, expect, it } from 'vitest';
import { SIZE_CLASSES, sizeClassFor } from './sizeClass';

describe('sizeClassFor', () => {
  it('asks for the smallest class that covers the screen in device pixels', () => {
    expect(sizeClassFor(1280, 800, 1)).toBe(1280);
    expect(sizeClassFor(1920, 1080, 1)).toBe(1920);
    expect(sizeClassFor(1512, 982, 2)).toBe(3840);
    expect(sizeClassFor(1440, 900, 2)).toBe(3840);
    expect(sizeClassFor(1280, 720, 1.5)).toBe(1920);
    expect(sizeClassFor(800, 1280, 2)).toBe(2560);
  });

  it('never asks for more than the background service keeps, nor for nonsense', () => {
    expect(sizeClassFor(3008, 1692, 2)).toBe(5120);
    expect(sizeClassFor(1920, 1080, Number.NaN)).toBe(1920);
    expect(sizeClassFor(1920, 1080, 0)).toBe(1920);
    expect(SIZE_CLASSES.at(-1)).toBe(5120);
  });
});
