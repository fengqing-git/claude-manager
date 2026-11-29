import { describe, expect, it } from 'vitest';
import { sizeForDrag, sizeForKey } from './edgeSize';

const limits = { min: 280, default: 360, max: 640 };
const shown = { width: 400, collapsed: false };
const narrowest = { width: 280, collapsed: false };

describe('an edge whose column can’t hide', () => {
  it('stops a drag at the narrow end instead of hiding the column', () => {
    expect(sizeForDrag(100, shown, limits, false)).toEqual(narrowest);
    expect(sizeForDrag(100, shown, limits)).toEqual({ width: 400, collapsed: true });
    expect(sizeForDrag(9000, shown, limits, false)).toEqual({ width: 640, collapsed: false });
  });

  it('answers only the keys that resize it', () => {
    expect(sizeForKey('ArrowLeft', false, narrowest, limits, false)).toEqual(narrowest);
    expect(sizeForKey('ArrowLeft', false, narrowest, limits)).toEqual({
      width: 280,
      collapsed: true,
    });
    expect(sizeForKey('Enter', false, shown, limits, false)).toBeNull();
    expect(sizeForKey('ArrowRight', true, shown, limits, false)).toEqual({
      width: 464,
      collapsed: false,
    });
    expect(sizeForKey('Home', false, shown, limits, false)).toEqual(narrowest);
    expect(sizeForKey('End', false, shown, limits, false)).toEqual({
      width: 640,
      collapsed: false,
    });
  });
});
