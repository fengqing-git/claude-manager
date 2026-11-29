import { type RefObject, useEffect } from 'react';
import type { TeamJob } from '@/ipc/types';
import { isNoteworthy, markSeen, setCardVisible } from './seen';

/** Most of the card on screen, in a window the person is looking at, counts as seen. */
const IN_SIGHT = 0.5;

/** Keeps track of whether a task's card is in sight, and counts what it shows as seen then. */
export function useSeenWhenVisible(
  element: RefObject<HTMLElement | null>,
  { id, state }: Pick<TeamJob, 'id' | 'state'>,
): void {
  useEffect(() => {
    const target = element.current;
    if (!id || !target || typeof IntersectionObserver === 'undefined') return;
    let isVisible = false;
    const observer = new IntersectionObserver(
      ([entry]) => {
        const next = Boolean(entry?.isIntersecting) && (entry?.intersectionRatio ?? 0) >= IN_SIGHT;
        if (next === isVisible) return;
        isVisible = next;
        setCardVisible(id, next);
        if (next && document.visibilityState === 'visible' && isNoteworthy(state)) {
          markSeen([{ id, state }]);
        }
      },
      { threshold: [0, IN_SIGHT, 1] },
    );
    observer.observe(target);
    return () => {
      observer.disconnect();
      if (isVisible) setCardVisible(id, false);
    };
  }, [element, id, state]);
}
