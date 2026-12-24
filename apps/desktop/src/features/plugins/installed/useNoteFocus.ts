import { type FocusEvent, type RefObject, useLayoutEffect, useRef } from 'react';
import { isSettled } from '@/ui/useSettledPress';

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

/** Gives `target` the keyboard, and at first keeps from it the keys that would press it. */
function moveTo(target: HTMLElement): void {
  target.focus({ preventScroll: true });
  const since = performance.now();
  const hold = (event: KeyboardEvent) => {
    if (event.key !== 'Enter' && event.key !== ' ') return;
    // One held down since before repeats for as long as it is held.
    if (!event.repeat && isSettled(since)) return;
    event.preventDefault();
    event.stopPropagation();
  };
  const release = () => target.removeEventListener('keydown', hold);
  target.addEventListener('keydown', hold);
  target.addEventListener('blur', release, { once: true });
}

/**
 * Keeps the keyboard with the note about a plugin's update, which changes by itself: an update
 * that begins, ends or fails takes away the button the keyboard is on. The first button of the
 * note that comes instead gets the keyboard, or the row's `menu` when there is none; a keyboard
 * that is anywhere else stays there. The second of two quick presses does nothing there: 「取消」
 * would undo what the first one began. The store's cards and pages do the same with their button
 * and the plugin's name.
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
        const next =
          note.current?.querySelector<HTMLElement>('button:not([disabled])') ?? menu.current;
        if (next) moveTo(next);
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
