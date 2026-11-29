import { useCallback } from 'react';

/** Where each scrolling part of the page was left, by team and part, while the app runs. */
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

/** Scrollers whose restore gave way to a scroll asked for by the page itself. */
const released = new WeakSet<Element>();

/**
 * The page is about to bring something into view in `element` (a role named in the address, a
 * role just made): that scroll wins, and the restore stops trying.
 */
export function releaseKeptScroll(element: Element | null | undefined): void {
  if (element) released.add(element);
}

/** The kept scroller around `inner`, to release before scrolling it into view. */
export function keptScrollerOf(inner: Element | null | undefined): Element | null {
  return inner?.closest('[data-kept-scroll]') ?? null;
}

/** Where `key` was left, for tests and for parts that restore on their own. */
export function keptScrollTop(key: string): number | undefined {
  return kept.get(key);
}

/**
 * A ref for a scrolling element that comes back where it was left: `key` names the part, as
 * `<team>:lineup`. While its content is still arriving it keeps trying for a moment, and stops
 * the moment the person scrolls, or the page scrolls it somewhere itself.
 */
export function useKeptScroll(key: string) {
  return useCallback(
    (element: HTMLElement | null) => {
      if (!element) return;
      element.dataset.keptScroll = '';
      released.delete(element);
      const wanted = kept.get(key) ?? 0;
      let isSettling = wanted > 0;
      /** Where the restore itself last put it: a scroll anywhere else came from someone else. */
      let placedAt: number | null = null;
      const place = () => {
        if (!isSettling) return;
        if (released.has(element)) {
          isSettling = false;
          return;
        }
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
