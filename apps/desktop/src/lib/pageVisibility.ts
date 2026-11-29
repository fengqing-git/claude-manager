import { useSyncExternalStore } from 'react';

/**
 * Nobody is looking at the page: its window is hidden (minimized, covered, on another Space) or
 * is not the window in front. The app keeps running at full speed behind other apps, where the
 * page never turns hidden, so a window that has lost focus counts as unseen too.
 */
export function isPageUnseen(): boolean {
  if (typeof document === 'undefined') return false;
  return document.visibilityState === 'hidden' || !document.hasFocus();
}

/** Calls `onChange` whenever the page may have come into or gone out of sight. */
export function subscribePageSight(onChange: () => void): () => void {
  document.addEventListener('visibilitychange', onChange);
  window.addEventListener('focus', onChange);
  window.addEventListener('blur', onChange);
  return () => {
    document.removeEventListener('visibilitychange', onChange);
    window.removeEventListener('focus', onChange);
    window.removeEventListener('blur', onChange);
  };
}

/** Marks the root while the page is unseen, where endless motion waits (ui/motion.css). */
export const UNSEEN = 'data-unseen';

/** Keeps `UNSEEN` on `root` current from now on. */
export function markUnseenPage(root: HTMLElement): () => void {
  const mark = () => root.toggleAttribute(UNSEEN, isPageUnseen());
  mark();
  return subscribePageSight(mark);
}

const isPageSeen = () => !isPageUnseen();

/** Whether the page is in front of the person, kept current. */
export function usePageSeen(): boolean {
  return useSyncExternalStore(subscribePageSight, isPageSeen, () => true);
}
