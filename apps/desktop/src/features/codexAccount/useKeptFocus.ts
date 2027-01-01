import { type FocusEvent, useCallback, useLayoutEffect, useMemo, useRef } from 'react';

/** Nowhere, or in something that is folding away. */
export function isLost(focused: Element | null): boolean {
  return focused === null || focused === document.body || focused.closest('[inert]') !== null;
}

/**
 * What matters most to whoever comes to `root` with the keyboard: the one thing to do, any other,
 * and only then what stands beside a heading, a menu before an explanation.
 */
export function buttonToStartAt(root: HTMLElement | null): HTMLElement | undefined {
  const all = [...(root?.querySelectorAll<HTMLElement>('button:not(:disabled)') ?? [])].filter(
    (button) => button.closest('[inert]') === null,
  );
  const hasMenu = (button: HTMLElement) => button.hasAttribute('aria-haspopup');
  const buttons = all.filter((button) => button.closest('header') === null);
  return (
    buttons.find((button) => button.dataset.variant === 'primary') ??
    buttons.find((button) => !hasMenu(button)) ??
    buttons[0] ??
    all.find(hasMenu) ??
    all[0]
  );
}

/** Put on what the keyboard waits at while something runs, where the only button calls that off. */
export const RESTS = { tabIndex: -1, 'data-focus-rests': true } as const;

function placeToRest(root: HTMLElement | null): HTMLElement | undefined {
  const all = [...(root?.querySelectorAll<HTMLElement>('[data-focus-rests]') ?? [])];
  return all.find((place) => place.closest('[inert]') === null);
}

/**
 * A button pressed here often goes away with what it did. Where the keyboard was in `ref`'s
 * element, it goes on at the button that matters most there now, each time `shown` changes.
 */
export function useKeptFocus<T extends HTMLElement>(shown: string) {
  const ref = useRef<T>(null);
  const had = useRef(false);
  const focusNext = useCallback(
    () =>
      (placeToRest(ref.current) ?? buttonToStartAt(ref.current))?.focus({ preventScroll: true }),
    [],
  );
  // biome-ignore lint/correctness/useExhaustiveDependencies: each time something else is shown
  useLayoutEffect(() => {
    if (had.current && isLost(document.activeElement)) focusNext();
  }, [shown, focusNext]);
  return useMemo(
    () => ({
      focusNext,
      props: {
        ref,
        onFocus: () => {
          had.current = true;
        },
        // Another window coming to the front leaves the focus where it was, and nothing tells of
        // an element that was taken away: both are still the keyboard's place.
        onBlur: (event: FocusEvent) => {
          had.current = document.activeElement === event.target;
        },
      },
    }),
    [focusNext],
  );
}
