import { type RefObject, useLayoutEffect, useRef } from 'react';
import type { Entry } from '../model/entry';

/** Nothing in here has the focus: what had it is gone, or can't be pressed any more. */
function isLost(): boolean {
  const active = document.activeElement;
  if (active instanceof HTMLButtonElement) return active.disabled;
  return active === null || active === document.body;
}

/**
 * Keeps whoever uses the keyboard on the card when what they pressed is replaced: the next
 * question starts at its first answer, a warning at its first button, and otherwise they are
 * back in the field. Without the keyboard here, nothing takes the focus.
 */
export function useFocusKept(
  card: RefObject<HTMLElement | null>,
  { page, phase: { kind } }: Entry,
): void {
  const last = useRef({ page, kind });
  useLayoutEffect(() => {
    const before = last.current;
    last.current = { page, kind };
    if (before.page === page && before.kind === kind) return;
    if (!isLost() || !document.documentElement.hasAttribute('data-keyboard')) return;
    const isWarned = kind === 'wordless' || kind === 'parting';
    const next = before.page === page ? 'textarea' : '[data-option], textarea';
    const target = isWarned ? '[data-foot] button' : next;
    card.current?.querySelector<HTMLElement>(target)?.focus();
  }, [card, page, kind]);
}
