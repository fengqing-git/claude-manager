import { type RefObject, useEffect, useState } from 'react';

/** Whether the element's parent is narrower than `width`, following it as the window resizes. */
export function useIsNarrow(element: RefObject<Element | null>, width: number): boolean {
  const [isNarrow, setIsNarrow] = useState(false);
  useEffect(() => {
    const parent = element.current?.parentElement;
    if (!parent) return;
    const check = () => setIsNarrow(parent.clientWidth < width);
    check();
    if (typeof ResizeObserver === 'undefined') return;
    const observer = new ResizeObserver(check);
    observer.observe(parent);
    return () => observer.disconnect();
  }, [element, width]);
  return isNarrow;
}
