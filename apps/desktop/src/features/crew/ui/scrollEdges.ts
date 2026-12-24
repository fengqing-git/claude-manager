import { useCallback } from 'react';

/**
 * A ref for a scroller whose content runs past an edge: `data-more-start` and `data-more-end`
 * say there is more before or after, for a soft fade on that side. `onScrolls` hears whether there
 * is anything to scroll.
 */
export function useScrollEdges(axis: 'x' | 'y', onScrolls?: (scrolls: boolean) => void) {
  return useCallback(
    (element: HTMLElement | null) => {
      if (!element) return;
      const mark = () => {
        const offset = axis === 'x' ? element.scrollLeft : element.scrollTop;
        const room =
          axis === 'x'
            ? element.scrollWidth - element.clientWidth
            : element.scrollHeight - element.clientHeight;
        element.toggleAttribute('data-more-start', offset > 1);
        element.toggleAttribute('data-more-end', offset < room - 1);
        onScrolls?.(room > 1);
      };
      mark();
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
      element.addEventListener('scroll', mark, { passive: true });
      return () => {
        sizes?.disconnect();
        joins?.disconnect();
        element.removeEventListener('scroll', mark);
      };
    },
    [axis, onScrolls],
  );
}
