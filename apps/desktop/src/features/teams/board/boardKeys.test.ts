import { describe, expect, it } from 'vitest';
import { cardAfter, isCardKey } from './boardKeys';

// Three lanes of cards, by the height of each card's middle; the middle lane is empty.
const COLUMNS = [[100, 220, 340], [], [90, 300]] as const;

describe('moving between the board’s cards with the keys', () => {
  it('goes up and down within a lane and stops at its ends', () => {
    expect(cardAfter(COLUMNS, { lane: 0, index: 0 }, 'ArrowDown')).toEqual({ lane: 0, index: 1 });
    expect(cardAfter(COLUMNS, { lane: 0, index: 1 }, 'ArrowUp')).toEqual({ lane: 0, index: 0 });
    expect(cardAfter(COLUMNS, { lane: 0, index: 0 }, 'ArrowUp')).toBeNull();
    expect(cardAfter(COLUMNS, { lane: 0, index: 2 }, 'ArrowDown')).toBeNull();
  });

  it('jumps to a lane’s first and last card with Home and End', () => {
    expect(cardAfter(COLUMNS, { lane: 0, index: 1 }, 'Home')).toEqual({ lane: 0, index: 0 });
    expect(cardAfter(COLUMNS, { lane: 0, index: 1 }, 'End')).toEqual({ lane: 0, index: 2 });
    expect(cardAfter(COLUMNS, { lane: 0, index: 2 }, 'End')).toBeNull();
  });

  it('goes sideways to the nearest card of the next lane that has cards', () => {
    // From the third card (340) of the first lane the empty lane is passed over, and the
    // second card of the last lane (300) is the one beside it.
    expect(cardAfter(COLUMNS, { lane: 0, index: 2 }, 'ArrowRight')).toEqual({ lane: 2, index: 1 });
    expect(cardAfter(COLUMNS, { lane: 2, index: 0 }, 'ArrowLeft')).toEqual({ lane: 0, index: 0 });
    expect(cardAfter(COLUMNS, { lane: 2, index: 0 }, 'ArrowRight')).toBeNull();
    expect(cardAfter(COLUMNS, { lane: 0, index: 0 }, 'ArrowLeft')).toBeNull();
  });

  it('takes the upper card when two are as near', () => {
    expect(cardAfter([[150], [100, 200]], { lane: 0, index: 0 }, 'ArrowRight')).toEqual({
      lane: 1,
      index: 0,
    });
  });

  it('leaves every other key alone', () => {
    expect(isCardKey('ArrowLeft')).toBe(true);
    expect(isCardKey('End')).toBe(true);
    expect(isCardKey('Enter')).toBe(false);
    expect(cardAfter(COLUMNS, { lane: 0, index: 0 }, 'PageDown')).toBeNull();
  });
});
