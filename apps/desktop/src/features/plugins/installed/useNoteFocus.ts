import { type FocusEvent, type RefObject, useLayoutEffect, useRef } from 'react';

const DIALOG = '[data-modal-overlay]';

/** Runs `then` once `dialog` has gone, after its own try at giving the keyboard back. */
function afterDialog(dialog: Element, then: () => void): void {
  const observer = new MutationObserver(() => {
    if (dialog.isConnected) return;
    observer.disconnect();
    requestAnimationFrame(then);
  });
  observer.observe(document.body, { childList: true });
}

/**
 * Keeps the keyboard with the note about a plugin's update, which changes by itself: an update
 * that begins, ends or fails takes away the button the keyboard is on. The first button of the
 * note that comes instead gets the keyboard, or the row's `menu` when there is none; a keyboard
 * that is anywhere else stays there.
 */
export function useNoteFocus(menu: RefObject<HTMLElement | null>) {
  const note = useRef<HTMLDivElement>(null);
  const focused = useRef<Element | null>(null);

  useLayoutEffect(() => {
    if (!focused.current || focused.current.isConnected) return;
    focused.current = null;
    const moveOn = () => {
      const active = document.activeElement;
      const dialog = active?.closest(DIALOG);
      if (dialog) {
        afterDialog(dialog, moveOn);
      } else if (!active || active === document.body) {
        const next = note.current?.querySelector('button') ?? menu.current;
        next?.focus({ preventScroll: true });
      }
    };
    moveOn();
  });

  return {
    ref: note,
    onFocus: ({ target }: FocusEvent) => {
      focused.current = target;
    },
    onBlur: ({ target, relatedTarget }: FocusEvent) => {
      // A window that went behind another keeps its focused element for when it is back, and a
      // dialog gives the keyboard back as it closes.
      if (target === document.activeElement || relatedTarget?.closest(DIALOG)) return;
      focused.current = null;
    },
  };
}
