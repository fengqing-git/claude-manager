import { type CSSProperties, type RefObject, useLayoutEffect, useState } from 'react';

interface Thumb {
  x: number;
  width: number;
  /** It was placed before: from now on it slides. */
  isLive: boolean;
}

/**
 * A segmented control's pill that slides under the option picked: where `selector` is inside
 * `list`, as `--_thumb-x` and `--_thumb-w`, and `data-thumb` once placed (`live` after the
 * first placing, so it never slides in from the side as the control appears).
 */
export function useThumb(
  list: RefObject<HTMLElement | null>,
  selector: string,
): { 'data-thumb'?: string; style?: CSSProperties } {
  const [thumb, setThumb] = useState<Thumb | null>(null);
  useLayoutEffect(() => {
    const place = () => {
      const option = list.current?.querySelector<HTMLElement>(selector);
      if (!option) return;
      const x = option.offsetLeft;
      const width = option.offsetWidth;
      setThumb((was) =>
        was && was.x === x && was.width === width ? was : { x, width, isLive: was !== null },
      );
    };
    place();
    const sizes = typeof ResizeObserver === 'function' ? new ResizeObserver(place) : null;
    if (list.current) sizes?.observe(list.current);
    return () => sizes?.disconnect();
  }, [list, selector]);
  if (!thumb) return {};
  return {
    'data-thumb': thumb.isLive ? 'live' : '',
    style: { '--_thumb-x': `${thumb.x}px`, '--_thumb-w': `${thumb.width}px` } as CSSProperties,
  };
}
