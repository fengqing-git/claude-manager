import { describe, expect, it } from 'vitest';
import { shownWidth, sizeForDrag, sizeForKey } from './sidebarSize';

const full = { width: 260, collapsed: false };
const hidden = { width: 260, collapsed: true };

describe('sidebar sizes', () => {
  it('follow a drag within the limits, and hide past half the narrow end keeping the width', () => {
    expect(sizeForDrag(300.4, full)).toEqual({ width: 300, collapsed: false });
    expect(sizeForDrag(900, full)).toEqual({ width: 320, collapsed: false });
    expect(sizeForDrag(120, full)).toEqual({ width: 180, collapsed: false });
    expect(sizeForDrag(89, full)).toEqual(hidden);
    // Dragged out again in the same drag, the sidebar takes the width the pointer reached.
    expect(sizeForDrag(200, hidden)).toEqual({ width: 200, collapsed: false });
    expect(shownWidth(hidden)).toBe(0);
    expect(shownWidth(full)).toBe(260);
  });

  it('answer the keys: steps, extremes, and hiding at the narrow end', () => {
    expect(sizeForKey('ArrowRight', false, full)).toEqual({ width: 276, collapsed: false });
    expect(sizeForKey('ArrowLeft', true, full)).toEqual({ width: 196, collapsed: false });
    expect(sizeForKey('ArrowLeft', false, { width: 180, collapsed: false })).toEqual({
      width: 180,
      collapsed: true,
    });
    expect(sizeForKey('Home', false, full)).toEqual({ width: 180, collapsed: false });
    expect(sizeForKey('End', false, full)).toEqual({ width: 320, collapsed: false });
    expect(sizeForKey('Enter', false, full)).toEqual(hidden);
    expect(sizeForKey('a', false, full)).toBeNull();
    // Hidden, the edge is gone; nothing answers.
    expect(sizeForKey('ArrowRight', false, hidden)).toBeNull();
  });
});
