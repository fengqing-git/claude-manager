import { type RefObject, useLayoutEffect, useState } from 'react';

/**
 * Whether a box holds more than it shows, so the keyboard needs to reach it to scroll. Measured
 * again when its size or `content` changes.
 */
export function useScrollable(ref: RefObject<HTMLElement | null>, content: unknown): boolean {
  const [isScrollable, setIsScrollable] = useState(false);
  // biome-ignore lint/correctness/useExhaustiveDependencies: `content` is what makes it grow.
  useLayoutEffect(() => {
    const element = ref.current;
    if (!element) return;
    const measure = () =>
      setIsScrollable(
        element.scrollHeight > element.clientHeight + 1 ||
          element.scrollWidth > element.clientWidth + 1,
      );
    measure();
    if (typeof ResizeObserver === 'undefined') return;
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    return () => observer.disconnect();
  }, [ref, content]);
  return isScrollable;
}
