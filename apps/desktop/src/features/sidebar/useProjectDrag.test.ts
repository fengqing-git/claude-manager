import { describe, expect, it } from 'vitest';
import { movedOrder } from './useProjectDrag';

describe('movedOrder', () => {
  const order = ['a', 'b', 'c', 'd'];

  it('puts the project in the gap it was dropped in', () => {
    expect(movedOrder(order, 'c', 0)).toEqual(['c', 'a', 'b', 'd']);
    expect(movedOrder(order, 'a', 4)).toEqual(['b', 'c', 'd', 'a']);
    expect(movedOrder(order, 'a', 2)).toEqual(['b', 'a', 'c', 'd']);
  });

  it('leaves the order as it was for the gaps either side of it, or an unknown project', () => {
    expect(movedOrder(order, 'b', 1)).toEqual(order);
    expect(movedOrder(order, 'b', 2)).toEqual(order);
    expect(movedOrder(order, 'x', 0)).toEqual(order);
  });
});
