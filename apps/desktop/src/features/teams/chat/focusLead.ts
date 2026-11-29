// Moving the keyboard to 監工's message box from elsewhere on the page: a member's live view
// says 「告訴監工」 and closes, and the box of the goal it names takes the focus once it shows.
import { type RefObject, useEffect } from 'react';

/** What a new goal's box answers to: `requestLeadFocus(NEW_GOAL_BOX)` asks for it alone. */
export const NEW_GOAL_BOX = 'new';

/** A request nobody takes in this long lapses, so a box shown later never takes it by surprise. */
const PENDING_MS = 3000;

/** Longer than a sheet takes to slide away, after which it gives the focus back to its opener. */
const SETTLE_MS = 400;

interface Target {
  /** The goal whose conversation the box talks to, or `NEW_GOAL_BOX`. */
  goal: string | undefined;
  focus: () => void;
}

const targets = new Set<Target>();
let pending: { goal: string | undefined; at: number } | null = null;

const takes = (target: Target, goal: string | undefined) =>
  goal === undefined || target.goal === goal;

/**
 * Asks 監工's box for `goal` (any box when none is named) to take the focus: now if it shows,
 * else as soon as it mounts, unless that takes longer than a moment.
 */
export function requestLeadFocus(goal?: string): void {
  const target = [...targets].find((one) => takes(one, goal));
  if (target) {
    pending = null;
    target.focus();
    return;
  }
  pending = { goal, at: Date.now() };
}

/** 監工's box for `goal`: takes the focus when asked, including just before it mounted. */
export function useLeadFocusTarget(field: RefObject<HTMLElement | null>, goal?: string): void {
  useEffect(() => {
    const target: Target = {
      goal,
      focus: () => {
        const put = () => field.current?.focus({ preventScroll: true });
        requestAnimationFrame(put);
        settle(put, () => document.activeElement === field.current);
      },
    };
    targets.add(target);
    if (pending && Date.now() - pending.at <= PENDING_MS && takes(target, pending.goal)) {
      pending = null;
      target.focus();
    } else if (pending && Date.now() - pending.at > PENDING_MS) {
      pending = null;
    }
    return () => {
      targets.delete(target);
    };
  }, [field, goal]);
}

/**
 * A sheet that asked gives the focus back to what opened it once it has slid away: the box takes
 * it again then, unless the person has pressed or typed anything since.
 */
function settle(put: () => void, isThere: () => boolean): void {
  let hasActed = false;
  const acted = () => {
    hasActed = true;
  };
  document.addEventListener('pointerdown', acted, true);
  document.addEventListener('keydown', acted, true);
  window.setTimeout(() => {
    document.removeEventListener('pointerdown', acted, true);
    document.removeEventListener('keydown', acted, true);
    if (!hasActed && !isThere()) put();
  }, SETTLE_MS);
}
