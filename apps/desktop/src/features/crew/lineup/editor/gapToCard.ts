import { type RefObject, useLayoutEffect, useState } from 'react';

const GAP = 10;
/** The panel's own width, as in `MemberEditor.module.css`. */
const WIDTH = 340;
/** What stays free between the panel and the window's edge. */
const EDGE = 12;

/**
 * How far from its card the panel stands. It goes to the side with more room, and React Aria
 * lets it stick out of the window where that is too little: over the card's edge instead.
 */
export function gapBeside(card: { left: number; right: number }, windowWidth: number): number {
  const room = Math.max(card.left, windowWidth - card.right);
  return Math.min(GAP, room - WIDTH - EDGE);
}

export function useGapToCard(card: RefObject<HTMLElement | null>): number {
  const [gap, setGap] = useState(GAP);
  useLayoutEffect(() => {
    const measure = () => {
      if (card.current) setGap(gapBeside(card.current.getBoundingClientRect(), window.innerWidth));
    };
    measure();
    window.addEventListener('resize', measure);
    return () => window.removeEventListener('resize', measure);
  }, [card]);
  return gap;
}
