import { type RefObject, useEffect, useRef } from 'react';
import { isBrowsingConversations } from '@/features/terminal/listFocus';
import { useScreenChange } from '@/features/terminal/useScreenChange';
import { onListLeft } from './atList';
import { isRowInSight, sidebarRow } from './sidebarDom';
import { useSidebarStore } from './sidebarStore';
import type { SidebarData } from './useSidebarData';

/** How long after it came on screen its row may still come up, as the list is read or unfolds. */
const COMES_UP_MS = 2000;

/** The person is at the list itself, with the pointer or the keyboard. */
function isWorkingIn(list: HTMLElement): boolean {
  return (
    list.matches(':hover') || list.contains(document.activeElement) || isBrowsingConversations()
  );
}

/**
 * The row on screen stays in sight: whatever brought another conversation up (a key, a
 * notification, one closed, the account or the app coming back), the list moves just far enough to
 * show it. Not under someone closing one row after another in the list. One in sight stays so when
 * the list is put in order as the person leaves it.
 */
export function useCurrentInSight(
  list: RefObject<HTMLElement | null>,
  scroller: RefObject<HTMLElement | null>,
  slot: number,
  { current, index, isHeld }: Pick<SidebarData, 'current' | 'index' | 'isHeld'>,
): void {
  const isListed = index !== null;
  const last = useRef<string | null>(null);
  const due = useRef<{ key: string; at: number; isMove: boolean } | null>(null);

  // biome-ignore lint/correctness/useExhaustiveDependencies: again once the list is read, which moves every row
  useEffect(() => {
    const isMove = last.current !== null && last.current !== current;
    last.current = current;
    due.current = current ? { key: current, at: Date.now(), isMove } : null;
  }, [current, isListed]);

  useScreenChange(slot, ({ isNew, isAfterClose }) => {
    if (isAfterClose && !isNew && list.current && isWorkingIn(list.current)) due.current = null;
  });

  useEffect(() => {
    if (!isHeld || !current) return;
    return onListLeft(() => {
      const row = sidebarRow(list.current, current);
      if (due.current || !row || !scroller.current || !isRowInSight(row, scroller.current)) return;
      due.current = { key: current, at: Date.now(), isMove: false };
    });
  }, [isHeld, current, list, scroller]);

  // After every layout of the list, until its row is there.
  useEffect(() => {
    if (!due.current) return;
    const timer = window.setTimeout(() => {
      const wanted = due.current;
      if (!wanted) return;
      // Asked to show a project, the list goes there instead.
      if (useSidebarStore.getState().reveal || Date.now() - wanted.at > COMES_UP_MS) {
        due.current = null;
        return;
      }
      const row = sidebarRow(list.current, wanted.key);
      if (!row) return;
      due.current = null;
      const isCalm = window.matchMedia?.('(prefers-reduced-motion: reduce)').matches;
      row.scrollIntoView({
        block: 'nearest',
        behavior: wanted.isMove && !isCalm ? 'smooth' : 'auto',
      });
    }, 0);
    return () => window.clearTimeout(timer);
  });
}
