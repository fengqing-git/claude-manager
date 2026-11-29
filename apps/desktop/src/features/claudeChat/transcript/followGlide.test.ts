import { describe, expect, it } from 'vitest';
import { arrivedBelow } from './followGlide';

describe('following the end', () => {
  it('glides over what arrived below the end last shown', () => {
    // A sent message, a streamed line: the end moves down by exactly what came in.
    expect(arrivedBelow({ moved: 172, shift: 0, isResize: false })).toBe(172);
  });

  it('jumps when rows above grew, as an image loading higher up', () => {
    expect(arrivedBelow({ moved: 640, shift: 640, isResize: false })).toBe(0);
  });

  it('glides only over the new part when both happen at once', () => {
    expect(arrivedBelow({ moved: 300, shift: 200, isResize: false })).toBe(100);
  });

  it('jumps when the view itself changed height', () => {
    expect(arrivedBelow({ moved: 48, shift: 0, isResize: true })).toBe(0);
  });

  it('jumps when the end last shown is gone', () => {
    expect(arrivedBelow({ moved: 120, shift: null, isResize: false })).toBe(0);
  });

  it('never glides backwards', () => {
    expect(arrivedBelow({ moved: -40, shift: 0, isResize: false })).toBe(0);
    expect(arrivedBelow({ moved: 80, shift: -30, isResize: false })).toBe(80);
  });
});
