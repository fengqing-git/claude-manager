import { type RefObject, useEffect, useRef } from 'react';
import { scrollerOf } from '../parts/scrollerOf';

/**
 * Asks for the next page while the end of the list is still a screen away, so scrolling
 * rarely meets the bottom. A failed page waits for its own 「重試」.
 */
export function useLoadMore(
  sentinel: RefObject<HTMLElement | null>,
  canLoad: boolean,
  load: () => void,
): void {
  const latest = useRef(load);
  latest.current = load;
  useEffect(() => {
    const element = sentinel.current;
    if (!element || !canLoad || typeof IntersectionObserver === 'undefined') return;
    const observer = new IntersectionObserver(
      (entries) => {
        if (entries.some((entry) => entry.isIntersecting)) latest.current();
      },
      { root: scrollerOf(element), rootMargin: '0px 0px 640px 0px' },
    );
    observer.observe(element);
    return () => observer.disconnect();
  }, [sentinel, canLoad]);
}
