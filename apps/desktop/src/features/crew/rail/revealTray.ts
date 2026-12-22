// Bringing 「等你決定」 to the person from elsewhere on the page: as soon as the list is drawn,
// however long that takes, its first thing takes the keyboard. Anything they do meanwhile, a press
// or a key, calls that off.
import { type RefObject, useEffect } from 'react';
import { create } from 'zustand';

const ACTS = ['pointerdown', 'keydown'] as const;

const useRequest = create<{ isAsked: boolean }>()(() => ({ isAsked: false }));

/** Lets the keyboard stay where it is; for whoever asked too, once it leaves the page. */
export function dropTrayRequest(): void {
  for (const act of ACTS) window.removeEventListener(act, dropTrayRequest, true);
  useRequest.setState({ isAsked: false });
}

/** Call after asking the side to show the list rather than a task. */
export function revealTray(): void {
  for (const act of ACTS) window.addEventListener(act, dropTrayRequest, true);
  useRequest.setState({ isAsked: true });
}

/** Answers it from `tray`, which is there while `hasEntries`. */
export function useTrayRequest(tray: RefObject<HTMLElement | null>, hasEntries: boolean): void {
  const isAsked = useRequest((state) => state.isAsked);
  useEffect(() => {
    const element = tray.current;
    if (!isAsked || !hasEntries || !element) return;
    // Told as soon as it has a size: hidden, or in a side still put away, it has none.
    const drawn = new ResizeObserver(() => {
      const entry = element.querySelector<HTMLElement>('[data-card-entry]:not([inert])');
      if (!entry || entry.getClientRects().length === 0) return;
      dropTrayRequest();
      const isCalm = window.matchMedia?.('(prefers-reduced-motion: reduce)').matches;
      entry.scrollIntoView?.({ block: 'nearest', behavior: isCalm ? 'auto' : 'smooth' });
      entry.querySelector<HTMLElement>('button, textarea')?.focus({ preventScroll: true });
    });
    drawn.observe(element);
    return () => drawn.disconnect();
  }, [isAsked, hasEntries, tray]);
}
