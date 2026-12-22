import { describe, expect, it } from 'vitest';
import { boxesOf, EDGE, GAP, layoutPile, PILL, type PileInput, ROW, WIDTH, without } from './pile';

const pileOf = (input: Partial<PileInput> = {}) =>
  layoutPile({
    ids: ['a', 'b', 'c'],
    openId: 'a',
    openHeight: 200,
    room: 600,
    isListing: false,
    beyond: 0,
    ...input,
  });

const page = { width: 404, height: 660 };

describe('the pile', () => {
  it('shows one card in full and the rest as lines over it', () => {
    const { slots, height, pill } = pileOf();
    expect(slots).toEqual([
      { id: 'a', y: 0, height: 200, isOpen: true, isTight: false },
      { id: 'b', y: 200 + GAP, height: ROW, isOpen: false, isTight: false },
      { id: 'c', y: 200 + 2 * GAP + ROW, height: ROW, isOpen: false, isTight: false },
    ]);
    expect(height).toBe(200 + 2 * (GAP + ROW));
    expect(pill).toBeNull();
  });

  it('shows three at most and counts the rest, with those the daemon holds back', () => {
    const { slots, height, pill, hidden } = pileOf({ ids: ['a', 'b', 'c', 'd', 'e'], beyond: 4 });
    expect(slots.map(({ id }) => id)).toEqual(['a', 'b', 'c']);
    expect(hidden).toBe(6);
    expect(pill).toBe(height + GAP);
  });

  it('keeps the open card in sight wherever it stands', () => {
    const { slots } = pileOf({ ids: ['a', 'b', 'c', 'd', 'e'], openId: 'e' });
    expect(slots.map(({ id }) => id)).toEqual(['a', 'b', 'e']);
    expect(slots.at(-1)).toMatchObject({ isOpen: true, height: 200 });
  });

  it('gives up lines before it cuts the open card', () => {
    const { slots, hidden } = pileOf({ openHeight: 240, room: 300 });
    expect(slots).toMatchObject([{ id: 'a', height: 240, isTight: false }]);
    expect(hidden).toBe(2);
  });

  it('lets a card higher than the room scroll inside', () => {
    const { slots, pill } = pileOf({ openHeight: 900, room: 300 });
    expect(slots).toMatchObject([{ id: 'a', height: 300 - PILL - GAP, isTight: true }]);
    expect(pill).toBe(300 - PILL);
  });

  it('never stands higher than the room it has', () => {
    for (const room of [120, 200, 333, 480, 700]) {
      for (const openHeight of [undefined, 44, 90, 180, 320, 640]) {
        for (const count of [1, 2, 3, 7]) {
          for (const isListing of [false, true]) {
            const ids = Array.from({ length: count }, (_, index) => `n${index}`);
            const openId = ids[count - 1] ?? null;
            const { view, pill, slots } = pileOf({ ids, openId, openHeight, room, isListing });
            expect(Math.max(view, pill === null ? 0 : pill + PILL)).toBeLessThanOrEqual(room);
            expect(slots.some(({ id }) => id === openId)).toBe(true);
          }
        }
      }
    }
  });

  it('scrolls through every card in the list, its buttons on top', () => {
    const ids = Array.from({ length: 20 }, (_, index) => `n${index}`);
    const { slots, height, view, pill, hidden } = pileOf({ ids, openId: 'n0', isListing: true });
    expect(slots).toHaveLength(20);
    expect(height).toBe(200 + 19 * (GAP + ROW));
    expect(view).toBe(600 - PILL - GAP);
    expect(pill).toBe(view + GAP);
    expect(hidden).toBe(0);
  });

  it('is nothing without cards', () => {
    const none = pileOf({ ids: [], openId: null });
    expect(none).toMatchObject({ slots: [], height: 0, pill: null });
    expect(boxesOf(none, false, 0, page)).toEqual([]);
  });
});

describe('where clicks belong to the page', () => {
  const x = page.width - EDGE - WIDTH;

  it('is each card and the pill, from the bottom right', () => {
    const pile = pileOf({ ids: ['a', 'b', 'c', 'd'] });
    const [first, second, , pill] = boxesOf(pile, false, 119.4, page);
    expect(first).toEqual({ x, y: page.height - EDGE - 200, width: WIDTH, height: 200 });
    expect(second).toEqual({
      x,
      y: page.height - EDGE - 200 - GAP - ROW,
      width: WIDTH,
      height: ROW,
    });
    expect(pill).toEqual({
      x: x + (WIDTH - 120) / 2,
      y: page.height - EDGE - pile.height - GAP - PILL,
      width: 120,
      height: PILL,
    });
  });

  it('is one box for a list, gaps and all', () => {
    const pile = pileOf({ isListing: true });
    const boxes = boxesOf(pile, true, 160, page);
    expect(boxes).toHaveLength(2);
    expect(boxes[0]).toMatchObject({ width: WIDTH, height: pile.view });
  });

  it('tells which boxes are new', () => {
    const box = { x: 1, y: 2, width: 3, height: 4 };
    expect(without([box, { ...box, y: 9 }], [{ ...box }])).toEqual([{ ...box, y: 9 }]);
  });
});
