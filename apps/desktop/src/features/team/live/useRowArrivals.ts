import { type RefObject, useLayoutEffect, useRef } from 'react';
import { canAnimate, motionDuration, motionEasing, motionScale } from '@/lib/motion/tokens';
import { useAppended } from './useAppended';

/** The drawn row that stands for `item`: rows name every item they hold in `data-item-id`. */
function rowOf(box: HTMLElement, item: string): HTMLElement | null {
  for (const element of box.querySelectorAll<HTMLElement>('[data-item-id]')) {
    if ((element.dataset.itemId ?? '').split(' ').includes(item)) return element;
  }
  return null;
}

/**
 * Rows a transcript grows by come in gently, as a row joining a list does: a short fade and a
 * small rise, transform and opacity only. The rows are drawn by the chat's frame, so they are
 * found by the item they show first. What was there when the transcript was read just shows.
 */
export function useRowArrivals(
  box: RefObject<HTMLElement | null>,
  items: readonly string[],
  isRead: boolean,
): void {
  const isAppended = useAppended(items, isRead);
  const played = useRef(new Set<string>());
  useLayoutEffect(() => {
    const element = box.current;
    if (!element || !canAnimate(element)) return;
    for (const item of items) {
      if (!isAppended(item) || played.current.has(item)) continue;
      played.current.add(item);
      const row = rowOf(element, item);
      if (!row) continue;
      const duration = motionDuration('short');
      const rise = 4 * motionScale();
      const arrival = row.animate(
        [
          { opacity: 0, transform: `translateY(${rise}px)` },
          { opacity: 1, transform: 'none' },
        ],
        { duration, easing: motionEasing('ease-out') },
      );
      // A hidden window may hold the timeline still; the row must not stay faded.
      window.setTimeout(() => arrival.cancel(), duration + 40);
    }
  });
}
