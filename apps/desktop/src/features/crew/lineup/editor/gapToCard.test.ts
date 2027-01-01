import { describe, expect, it } from 'vitest';
import { gapBeside } from './gapToCard';

describe('where a card’s settings stand beside it', () => {
  it('keeps its distance where there is room on one side', () => {
    expect(gapBeside({ left: 240, right: 528 }, 1180)).toBe(10);
    // The last card of a row: the panel goes to its other side.
    expect(gapBeside({ left: 860, right: 1160 }, 1180)).toBe(10);
  });

  it('goes over the card’s edge rather than out of the least window', () => {
    const card = { left: 243, right: 528 };
    const gap = gapBeside(card, 860);
    expect(card.right + gap + 340).toBe(860 - 12);
  });
});
