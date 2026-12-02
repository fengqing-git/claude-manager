import { useEffect, useRef } from 'react';
import { useLineupStore } from './store';

/** How much of a card counts as showing it: its sentence and a first member. */
const SEEN_HEIGHT = 96;

/**
 * Brings a lineup's card in the conversation into view and gives it the keyboard; false when the
 * conversation does not show it now.
 */
export function revealLineup(lineup: string): boolean {
  const card = document.querySelector<HTMLElement>(`[data-lineup="${CSS.escape(lineup)}"]`);
  if (!card) return false;
  const isCalm = window.matchMedia?.('(prefers-reduced-motion: reduce)').matches;
  card.scrollIntoView?.({ block: 'center', behavior: isCalm ? 'auto' : 'smooth' });
  card.querySelector<HTMLElement>('[data-lineup-heading]')?.focus({ preventScroll: true });
  return true;
}

/** Keeps the store told whether the card is on screen, while it waits for a decision. */
export function useInViewMark(lineup: string, isWatched: boolean) {
  const box = useRef<HTMLDivElement>(null);
  const setInView = useLineupStore((state) => state.setInView);
  useEffect(() => {
    const element = box.current;
    if (!isWatched || !element) return;
    // Without an observer (an old engine, a test) the card counts as seen: no pin then.
    if (typeof IntersectionObserver === 'undefined') {
      setInView(lineup, true);
      return () => setInView(lineup, false);
    }
    const observer = new IntersectionObserver(
      (entries) => {
        const entry = entries.at(-1);
        if (!entry) return;
        const seen = Math.min(SEEN_HEIGHT, entry.boundingClientRect.height);
        setInView(lineup, entry.isIntersecting && entry.intersectionRect.height >= seen);
      },
      { threshold: Array.from({ length: 21 }, (_, step) => step / 20) },
    );
    observer.observe(element);
    return () => {
      observer.disconnect();
      setInView(lineup, false);
    };
  }, [lineup, isWatched, setInView]);
  return box;
}
