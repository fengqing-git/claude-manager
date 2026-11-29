import { type RefObject, useCallback, useEffect, useLayoutEffect, useRef } from 'react';

/** Focus lost to the page as a dialog closes comes back a moment later; look again then. */
const REFOCUS_CHECKS_MS = [0, 150, 450];

/**
 * When the pause and cancel buttons go away as the task ends, the focus they had, or were
 * about to get back from the confirm dialog, moves to what is left rather than to nowhere.
 */
export function useFocusKept(
  container: RefObject<HTMLElement | null>,
  isGone: boolean,
  fallback: () => HTMLElement | null,
) {
  const lastFocused = useRef<HTMLElement | null>(null);
  useEffect(() => {
    const element = container.current;
    if (!element) return;
    const onFocusIn = (event: FocusEvent) => {
      if (event.target instanceof HTMLElement) lastFocused.current = event.target;
    };
    const onFocusOut = (event: FocusEvent) => {
      const next = event.relatedTarget;
      if (next instanceof Node && !element.contains(next)) lastFocused.current = null;
    };
    element.addEventListener('focusin', onFocusIn);
    element.addEventListener('focusout', onFocusOut);
    return () => {
      element.removeEventListener('focusin', onFocusIn);
      element.removeEventListener('focusout', onFocusOut);
    };
  }, [container]);
  useLayoutEffect(() => {
    const focused = lastFocused.current;
    if (!isGone || !focused || focused.isConnected) return;
    lastFocused.current = null;
    const refocus = () => {
      const active = document.activeElement;
      if (!active || active === document.body) fallback()?.focus();
    };
    refocus();
    const timers = REFOCUS_CHECKS_MS.map((delay) => window.setTimeout(refocus, delay));
    return () => {
      for (const timer of timers) window.clearTimeout(timer);
    };
  }, [isGone, fallback]);
  /** The dialog gives the focus back to `element`; count it as already there. */
  return useCallback((element: HTMLElement | null) => {
    lastFocused.current = element;
  }, []);
}
