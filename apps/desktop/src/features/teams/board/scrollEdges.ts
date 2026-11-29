import { useCallback } from 'react';

/** How far the board was scrolled sideways, by team, while the app runs. */
const keptLeft = new Map<string, number>();
const MAX_KEPT = 50;

function keepLeft(key: string, left: number): void {
  keptLeft.delete(key);
  keptLeft.set(key, left);
  if (keptLeft.size > MAX_KEPT) {
    const oldest = keptLeft.keys().next().value;
    if (oldest !== undefined) keptLeft.delete(oldest);
  }
}

/**
 * A ref for a scroller whose content runs past an edge: `data-more-start` and `data-more-end`
 * say there is more before or after, for a soft fade on that side. Sideways scrollers given a
 * `keep` key come back where they were left, as the page's `useKeptScroll` does downwards.
 */
export function useScrollEdges(axis: 'x' | 'y', keep?: string) {
  return useCallback(
    (element: HTMLElement | null) => {
      if (!element) return;
      if (keep !== undefined && axis === 'x') {
        const wanted = keptLeft.get(keep);
        if (wanted !== undefined) element.scrollLeft = wanted;
      }
      const mark = () => {
        const offset = axis === 'x' ? element.scrollLeft : element.scrollTop;
        const room =
          axis === 'x'
            ? element.scrollWidth - element.clientWidth
            : element.scrollHeight - element.clientHeight;
        element.toggleAttribute('data-more-start', offset > 1);
        element.toggleAttribute('data-more-end', offset < room - 1);
      };
      mark();
      const onScroll = () => {
        if (keep !== undefined && axis === 'x') keepLeft(keep, element.scrollLeft);
        mark();
      };
      const sizes = typeof ResizeObserver === 'function' ? new ResizeObserver(mark) : null;
      sizes?.observe(element);
      for (const child of element.children) sizes?.observe(child);
      const joins =
        typeof MutationObserver === 'function'
          ? new MutationObserver(() => {
              sizes?.disconnect();
              sizes?.observe(element);
              for (const child of element.children) sizes?.observe(child);
              mark();
            })
          : null;
      joins?.observe(element, { childList: true });
      element.addEventListener('scroll', onScroll, { passive: true });
      return () => {
        sizes?.disconnect();
        joins?.disconnect();
        element.removeEventListener('scroll', onScroll);
      };
    },
    [axis, keep],
  );
}
