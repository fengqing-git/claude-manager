import { describe, expect, it } from 'vitest';
import { nearestSlot, placed } from './useCardDrag';

const slots = [
  { x: 100, y: 50 },
  { x: 300, y: 50 },
  { x: 100, y: 200 },
];

describe('a card carried over its group', () => {
  it('takes the nearest place', () => {
    expect(nearestSlot(slots, { x: 190, y: 60 })).toBe(0);
    expect(nearestSlot(slots, { x: 230, y: 60 })).toBe(1);
    expect(nearestSlot(slots, { x: 160, y: 170 })).toBe(2);
  });

  it('puts the others around it', () => {
    expect(placed(['a', 'b', 'c'], 'a', 2)).toEqual(['b', 'c', 'a']);
    expect(placed(['a', 'b', 'c'], 'c', 0)).toEqual(['c', 'a', 'b']);
    expect(placed(['a', 'b', 'c'], 'b', 1)).toEqual(['a', 'b', 'c']);
  });
});
