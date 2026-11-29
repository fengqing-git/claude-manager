import { type RefObject, useEffect, useRef } from 'react';
import { isDialogOpen } from './kit/isDialogOpen';
import { isShown } from './kit/isShown';

function isEditable(element: Element | null): boolean {
  return (
    element instanceof HTMLTextAreaElement ||
    element instanceof HTMLInputElement ||
    (element instanceof HTMLElement && element.isContentEditable)
  );
}

/**
 * The primary action of the first waiting card, whatever it asks: its button takes the focus when
 * the card comes first, and ⌘↩ / Ctrl+Enter runs it from anywhere. `run` is null while the action
 * cannot be taken (a question not yet answered): the keys are still kept from the box below.
 */
export function usePrimaryShortcut(
  button: RefObject<HTMLElement | null>,
  isActive: boolean,
  run: (() => void) | null,
): void {
  const action = useRef(run);
  useEffect(() => {
    action.current = run;
  });

  // A focused field keeps the focus: the next Space or Enter would otherwise answer the card.
  useEffect(() => {
    if (isActive && !isEditable(document.activeElement)) {
      button.current?.focus({ preventScroll: true });
    }
  }, [isActive, button]);

  useEffect(() => {
    if (!isActive) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== 'Enter' || !(event.ctrlKey || event.metaKey)) return;
      // Holding the keys must not answer the next card too, and a card behind a dialog stays put.
      if (event.repeat || !isShown(button.current)) return;
      if (isDialogOpen()) return;
      event.preventDefault();
      event.stopPropagation();
      action.current?.();
    };
    window.addEventListener('keydown', onKeyDown, { capture: true });
    return () => window.removeEventListener('keydown', onKeyDown, { capture: true });
  }, [isActive, button]);
}
