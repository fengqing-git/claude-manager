// Whether the person is at the conversation list: the pointer over its rows, the keyboard among
// them or in one of its fields, or a menu or dialog open that a row of it brought up. What they
// are about to choose keeps its place until they leave (`useHeldOrder`).
import { type RefObject, useEffect } from 'react';
import { isBrowsingConversations, isOverListRow } from '@/features/terminal/listFocus';

let isPointerThere = false;
const listeners = new Set<() => void>();

export function isAtList(): boolean {
  return document.hasFocus() && (isPointerThere || isBrowsingConversations() || isOverListRow());
}

/** Hears that the person left the list, or that they still are elsewhere. */
export function onListLeft(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

function look(): void {
  if (isAtList()) return;
  for (const listener of [...listeners]) listener();
}

/** Follows the person in and out of what the rows scroll in, while the list is there. */
export function useAtList(scroller: RefObject<HTMLElement | null>): void {
  useEffect(() => {
    const rows = scroller.current;
    if (!rows) return;
    const goTo = (target: EventTarget | null) => {
      const wasThere = isPointerThere;
      isPointerThere = target instanceof Node && rows.contains(target);
      if (wasThere && !isPointerThere) look();
    };
    const onPointerOver = ({ target, buttons }: PointerEvent) => {
      // A folder on its way to another place may leave the list.
      if (buttons === 0) goTo(target);
    };
    const onPointerUp = ({ target }: PointerEvent) => goTo(target);
    const onPointerGone = ({ buttons }: PointerEvent) => {
      if (buttons === 0) goTo(null);
    };
    // Between two rows the focus is nowhere for a moment.
    let timer: number | undefined;
    const onFocusChange = () => {
      window.clearTimeout(timer);
      timer = window.setTimeout(look, 0);
    };
    const page = document.documentElement;
    document.addEventListener('pointerover', onPointerOver);
    document.addEventListener('pointerup', onPointerUp);
    page.addEventListener('pointerleave', onPointerGone);
    document.addEventListener('focusin', onFocusChange);
    document.addEventListener('focusout', onFocusChange);
    window.addEventListener('blur', onFocusChange);
    return () => {
      window.clearTimeout(timer);
      document.removeEventListener('pointerover', onPointerOver);
      document.removeEventListener('pointerup', onPointerUp);
      page.removeEventListener('pointerleave', onPointerGone);
      document.removeEventListener('focusin', onFocusChange);
      document.removeEventListener('focusout', onFocusChange);
      window.removeEventListener('blur', onFocusChange);
      goTo(null);
    };
  }, [scroller]);
}
