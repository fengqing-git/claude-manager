import { useCallback } from 'react';

/** Where each scrolling part of the page was left, by project and part, while the app runs. */
const kept = new Map<string, number>();
const MAX_KEPT = 200;
/** How long a restore waits for content that is still arriving to be tall enough. */
const SETTLE_MS = 1200;

function keep(key: string, top: number): void {
  kept.delete(key);
  kept.set(key, top);
  if (kept.size > MAX_KEPT) {
    const oldest = kept.keys().next().value;
    if (oldest !== undefined) kept.delete(oldest);
  }
}

/**
 * A ref for a scrolling element that comes back where it was left: `key` names the part, as
 * `<project>:rail`. While its content is still arriving it keeps trying for a moment, and stops
 * the moment the person scrolls, or the page scrolls it somewhere itself.
 */
export function useKeptScroll(key: string) {
  return useCallback(
    (element: HTMLElement | null) => {
      if (!element) return;
      const wanted = kept.get(key) ?? 0;
      let isSettling = wanted > 0;
      /** Where the restore itself last put it: a scroll anywhere else came from someone else. */
      let placedAt: number | null = null;
      const place = () => {
        if (!isSettling) return;
        element.scrollTop = wanted;
        placedAt = element.scrollTop;
        if (Math.abs(placedAt - wanted) < 1) isSettling = false;
      };
      place();
      const grows = typeof ResizeObserver === 'function' ? new ResizeObserver(place) : null;
      if (isSettling && grows) {
        for (const child of element.children) grows.observe(child);
      }
      const stop = window.setTimeout(() => {
        isSettling = false;
        grows?.disconnect();
      }, SETTLE_MS);
      const onScroll = () => {
        // A scroll the restore did not make (the page bringing a role into view) wins.
        if (isSettling && placedAt !== null && Math.abs(element.scrollTop - placedAt) >= 1) {
          isSettling = false;
          grows?.disconnect();
        }
        if (!isSettling) keep(key, element.scrollTop);
      };
      const onIntent = () => {
        isSettling = false;
        grows?.disconnect();
      };
      element.addEventListener('scroll', onScroll, { passive: true });
      element.addEventListener('wheel', onIntent, { passive: true });
      element.addEventListener('pointerdown', onIntent, { passive: true });
      element.addEventListener('keydown', onIntent);
      return () => {
        window.clearTimeout(stop);
        grows?.disconnect();
        if (!isSettling) keep(key, element.scrollTop);
        element.removeEventListener('scroll', onScroll);
        element.removeEventListener('wheel', onIntent);
        element.removeEventListener('pointerdown', onIntent);
        element.removeEventListener('keydown', onIntent);
      };
    },
    [key],
  );
}
