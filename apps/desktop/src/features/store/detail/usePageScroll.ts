import { type RefObject, useEffect, useState } from 'react';
import { scrollerOf } from '../parts/scrollerOf';

/** Whether the element has scrolled up out of the page, so the header can take its place. */
export function useScrolledPast(target: RefObject<HTMLElement | null>, isReady: boolean): boolean {
  const [isPast, setIsPast] = useState(false);
  useEffect(() => {
    const element = target.current;
    if (!element || !isReady || typeof IntersectionObserver === 'undefined') return;
    const root = scrollerOf(element);
    const observer = new IntersectionObserver(
      ([entry]) => {
        if (!entry) return;
        const rootTop = entry.rootBounds?.top ?? 0;
        setIsPast(!entry.isIntersecting && entry.boundingClientRect.top < rootTop);
      },
      { root },
    );
    observer.observe(element);
    return () => observer.disconnect();
  }, [target, isReady]);
  return isPast;
}

/**
 * Whether a column fits the page's height, so it may stay in view while the page scrolls;
 * a taller one scrolls along, or its end could not be reached.
 */
export function useFitsInView(target: RefObject<HTMLElement | null>, isReady: boolean): boolean {
  const [fits, setFits] = useState(false);
  useEffect(() => {
    const element = target.current;
    if (!element || !isReady || typeof ResizeObserver === 'undefined') return;
    const root = scrollerOf(element);
    if (!root) return;
    const measure = () => setFits(element.offsetHeight + 24 <= root.clientHeight);
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    observer.observe(root);
    return () => observer.disconnect();
  }, [target, isReady]);
  return fits;
}
