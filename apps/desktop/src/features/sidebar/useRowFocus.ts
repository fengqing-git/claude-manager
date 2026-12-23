// The keyboard's place in the list. When the row it is on goes (a conversation deleted, a new one
// closed before a word was said in it), it moves on to the row beside it; and it comes back to its
// row, or to the one beside it, once the menu or the dialog opened from there has closed.
import { type RefObject, useEffect, useRef } from 'react';
import { isListFocused, noteListRow, OVER_THE_LIST } from '@/features/terminal/listFocus';
import { SIDEBAR_ROW, sidebarRows } from './sidebarDom';
import type { SidebarTree } from './sidebarTree';

interface Place {
  row: HTMLElement;
  key: string;
  /** A new conversation's row goes by its session once it has one; its tab stays the same. */
  tab: string | undefined;
  /** The keys of all rows, as they were while this one was there. */
  order: readonly string[];
}

const keyOf = (row: HTMLElement) => row.dataset.key ?? '';

const placeOf = (row: HTMLElement, order: readonly string[]): Place => ({
  row,
  key: keyOf(row),
  tab: row.dataset.tab,
  order,
});

/**
 * The row to go on at when `key`'s is gone: the conversation after it, or the row before it when
 * another folder begins there.
 */
export function rowBeside(
  key: string,
  order: readonly string[],
  isLeft: (key: string) => boolean,
  isConversation: (key: string) => boolean,
): string | null {
  const at = order.indexOf(key);
  if (at < 0) return null;
  const after = order.slice(at + 1).find(isLeft);
  if (after !== undefined && isConversation(after)) return after;
  return order.slice(0, at).findLast(isLeft) ?? after ?? null;
}

export function useRowFocus(scroller: RefObject<HTMLElement | null>, tree: SidebarTree): void {
  const latest = useRef(tree);
  latest.current = tree;

  useEffect(() => {
    const container = scroller.current;
    if (!container) return;
    let place: Place | null = null;
    let frame: number | null = null;
    let looks = 0;
    const isNowhere = () => document.activeElement === document.body || isListFocused();

    const note = (row: HTMLElement | null) => {
      place = row && placeOf(row, sidebarRows(container).map(keyOf));
      noteListRow(row);
    };

    const settle = () => {
      if (!place) return;
      const { key, tab, order } = place;
      const rows = new Map(sidebarRows(container).map((row) => [keyOf(row), row]));
      const own =
        rows.get(key) ?? (tab && [...rows.values()].find((row) => row.dataset.tab === tab));
      if (own) place = placeOf(own, [...rows.keys()]);
      if (!isNowhere()) return;
      const { byKey } = latest.current;
      const beside = rowBeside(
        key,
        order,
        (other) => rows.has(other),
        (other) => byKey.has(other),
      );
      const next = own || rows.get(beside ?? '');
      if (next) next.focus();
      else note(null);
    };

    const look = () => {
      looks -= 1;
      settle();
      frame = looks > 0 ? requestAnimationFrame(look) : null;
    };

    const onFocusIn = ({ target }: FocusEvent) => {
      if (!(target instanceof Element)) return;
      const row = target.closest<HTMLElement>(SIDEBAR_ROW);
      if (row && container.contains(row)) note(row);
      else if (isListFocused() && place && (frame !== null || !place.row.isConnected)) return;
      else if (!target.closest(OVER_THE_LIST)) note(null);
    };
    const onFocusOut = ({ target, relatedTarget }: FocusEvent) => {
      if (relatedTarget !== null || !document.hasFocus()) return;
      // Onto nothing, as by a click beside the rows. A row that goes may tell of it like this too.
      queueMicrotask(() => {
        if (target instanceof Element && target.isConnected && isNowhere()) note(null);
      });
    };

    // An overlay's own way of giving the keyboard back is a frame it asked for before this one.
    // The second look is for the tree: it takes the keyboard itself once it hears that the row it
    // knew is gone, which may be after the first.
    const observer = new MutationObserver(() => {
      if (!place) return;
      looks = 2;
      frame ??= requestAnimationFrame(look);
    });
    observer.observe(container, { childList: true, subtree: true });
    observer.observe(document.body, { childList: true });
    document.addEventListener('focusin', onFocusIn);
    container.addEventListener('focusout', onFocusOut);
    return () => {
      observer.disconnect();
      document.removeEventListener('focusin', onFocusIn);
      container.removeEventListener('focusout', onFocusOut);
      if (frame !== null) cancelAnimationFrame(frame);
      noteListRow(null);
    };
  }, [scroller]);
}
