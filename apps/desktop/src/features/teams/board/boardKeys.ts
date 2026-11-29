// Moving between the board's cards with the arrow keys: up and down within a lane, left and
// right to the card beside it in the next lane that has cards, Home and End to a lane's ends.

/** A card's place: its lane and its row. */
export interface CardPlace {
  lane: number;
  index: number;
}

/** The cards of each lane, top to bottom, by the height of their middles. */
export type CardColumns = readonly (readonly number[])[];

const KEYS = new Set(['ArrowUp', 'ArrowDown', 'ArrowLeft', 'ArrowRight', 'Home', 'End']);

export function isCardKey(key: string): boolean {
  return KEYS.has(key);
}

/** The card an arrow key moves to from `from`, or null at the board's edge. */
export function cardAfter(columns: CardColumns, from: CardPlace, key: string): CardPlace | null {
  const lane = columns[from.lane];
  if (!lane) return null;
  switch (key) {
    case 'ArrowUp':
      return from.index > 0 ? { lane: from.lane, index: from.index - 1 } : null;
    case 'ArrowDown':
      return from.index < lane.length - 1 ? { lane: from.lane, index: from.index + 1 } : null;
    case 'Home':
      return from.index > 0 ? { lane: from.lane, index: 0 } : null;
    case 'End':
      return from.index < lane.length - 1 ? { lane: from.lane, index: lane.length - 1 } : null;
    case 'ArrowLeft':
    case 'ArrowRight': {
      const step = key === 'ArrowRight' ? 1 : -1;
      const middle = lane[from.index] ?? 0;
      for (let at = from.lane + step; at >= 0 && at < columns.length; at += step) {
        const next = columns[at];
        if (!next || next.length === 0) continue;
        return { lane: at, index: nearest(next, middle) };
      }
      return null;
    }
    default:
      return null;
  }
}

/** The row whose middle is closest to `middle`; the upper one on a tie. */
function nearest(middles: readonly number[], middle: number): number {
  let best = 0;
  let distance = Number.POSITIVE_INFINITY;
  middles.forEach((value, index) => {
    const gap = Math.abs(value - middle);
    if (gap < distance) {
      best = index;
      distance = gap;
    }
  });
  return best;
}
