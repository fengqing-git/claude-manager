import { useEffect, useReducer, useRef } from 'react';

/** How long an arrival stays marked: its entrance is over well before. */
const HOLD_MS = 700;

/**
 * Which of `ids` joined after the list first showed: 陣容's member cards that join pop in, the
 * board's lanes fade in (`data-arrived`), while what was there when the list appeared just
 * shows, so coming back to the mode never replays every one. The mark is let go once the
 * entrance is over: a later reorder moves the element, which would start its animation again.
 * Vertical lists use `lib/motion/useListMotion` instead.
 */
export function useArrivals(ids: readonly string[]): (id: string) => boolean {
  const seen = useRef<Set<string> | null>(null);
  const arrived = useRef(new Set<string>());
  const [, letGo] = useReducer((count: number) => count + 1, 0);
  if (seen.current === null) {
    seen.current = new Set(ids);
  } else {
    for (const id of ids) {
      if (!seen.current.has(id)) {
        seen.current.add(id);
        arrived.current.add(id);
      }
    }
  }
  // A timer, not the animation's end: a hidden window may never finish it.
  useEffect(() => {
    if (arrived.current.size === 0) return;
    const timer = window.setTimeout(() => {
      arrived.current.clear();
      letGo();
    }, HOLD_MS);
    return () => window.clearTimeout(timer);
  });
  const fresh = arrived.current;
  return (id) => fresh.has(id);
}
