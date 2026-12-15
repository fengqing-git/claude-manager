import { type RefObject, useLayoutEffect, useState } from 'react';

/**
 * Whether `name` is cut short while the rest of its line shows whole. Each new width tries the
 * whole line first, then gives way again if the name no longer fits.
 */
export function useNameIsCut(
  lineRef: RefObject<HTMLElement | null>,
  nameRef: RefObject<HTMLElement | null>,
  text: string,
): boolean {
  const [width, setWidth] = useState(0);
  const [isCut, setCut] = useState(false);
  useLayoutEffect(() => {
    const line = lineRef.current;
    if (!line || typeof ResizeObserver === 'undefined') return;
    const observer = new ResizeObserver((entries) => {
      setWidth(Math.round(entries[0]?.contentRect.width ?? 0));
    });
    observer.observe(line);
    return () => observer.disconnect();
  }, [lineRef]);
  // biome-ignore lint/correctness/useExhaustiveDependencies: a new width or name tries the whole line again.
  useLayoutEffect(() => setCut(false), [width, text]);
  useLayoutEffect(() => {
    if (isCut) return;
    const name = nameRef.current;
    if (name && name.scrollWidth > name.clientWidth + 0.5) setCut(true);
  });
  return isCut;
}
