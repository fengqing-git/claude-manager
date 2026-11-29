import { type RefObject, useCallback, useLayoutEffect, useRef, useState } from 'react';
import type { MotionField } from '../motion/MotionField';
import type { MapCamera } from './useMapCamera';

interface MapFocus {
  key: string;
  isVisible: boolean;
}

/**
 * Where the keyboard is on the map, mirrored from the outline list. When the node under it goes
 * (its task ended or was removed, its goal closed), the focus moves to what held it, so Escape
 * and Tab keep working and no ring or card is left behind.
 */
export function useMapFocus(
  canvas: RefObject<HTMLElement | null>,
  field: MotionField,
  camera: Pick<MapCamera, 'reveal'>,
  /** Every node the outline lists now. */
  listed: ReadonlySet<string>,
  /** Where the focus goes when `key` is no longer listed. */
  fallbackOf: (key: string) => string | null,
) {
  const [focus, setFocus] = useState<MapFocus | null>(null);
  const lastKey = useRef<string | null>(null);
  const fallback = useRef(fallbackOf);
  fallback.current = fallbackOf;

  const focusOutline = useCallback(
    (key: string) => {
      const target = canvas.current?.querySelector<HTMLElement>(
        `[data-outline="${CSS.escape(key)}"]`,
      );
      target?.focus();
      return Boolean(target);
    },
    [canvas],
  );

  const onFocusNode = useCallback(
    (key: string | null, isVisible: boolean) => {
      setFocus(key ? { key, isVisible } : null);
      if (key) lastKey.current = key;
      const pose = key ? field.target(key) : undefined;
      // Nothing hidden is brought into view: a receded goal is out of sight on purpose.
      if (pose && isVisible && pose.opacity > 0.01) camera.reveal(pose);
    },
    [field, camera.reveal],
  );

  useLayoutEffect(() => {
    const key = lastKey.current;
    if (!key || listed.has(key)) return;
    lastKey.current = null;
    setFocus((current) => (current && !listed.has(current.key) ? null : current));
    const active = document.activeElement;
    // Only a focus that fell to the page is taken back; one the person moved elsewhere stays.
    if (active && active !== document.body) return;
    const next = fallback.current(key);
    if (next) focusOutline(next);
  }, [listed, focusOutline]);

  return {
    focused: focus?.isVisible ? focus.key : null,
    onFocusNode,
    focusOutline,
  };
}
