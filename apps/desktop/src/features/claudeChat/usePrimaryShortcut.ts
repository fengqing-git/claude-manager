import { createContext, type RefObject, useContext, useEffect, useRef } from 'react';
import { EMPTY_DRAFT, readDraft, useDraftStore } from './draft/draftStore';
import { isDialogOpen } from './kit/isDialogOpen';
import { isShown } from './kit/isShown';
import { isMessageBox, tabOfMessageBox } from './kit/messageBox';

/** The tab whose card asks. */
export const CardTab = createContext('');

function isEditable(element: EventTarget | null): element is HTMLElement {
  return (
    element instanceof HTMLTextAreaElement ||
    element instanceof HTMLInputElement ||
    (element instanceof HTMLElement && element.isContentEditable)
  );
}

function isWithin(card: Element | null | undefined, target: EventTarget | null): boolean {
  return target instanceof Node && card?.contains(target) === true;
}

/** Whether a message box holds something to send; blanks alone are nothing. */
function holdsMessage({ text, images, files }: ReturnType<typeof readDraft>): boolean {
  return text.trim() !== '' || images.length > 0 || files.length > 0;
}

/** Whether ⌘↩ sends what the message box beside the card holds, so it is no key of the card's. */
export function useBoxTakesShortcut(): boolean {
  const tabId = useContext(CardTab);
  return useDraftStore((state) => holdsMessage(state.drafts[tabId] ?? EMPTY_DRAFT));
}

/** Whether these keys were pressed in a tab's own message box that holds something to send. */
function isSendingMessage(target: EventTarget | null): boolean {
  const tabId = target instanceof Element ? tabOfMessageBox(target) : null;
  return tabId !== null && holdsMessage(readDraft(tabId));
}

/**
 * The primary action of the first waiting card, whatever it asks: its button takes the focus when
 * the card comes first, and ⌘↩ / Ctrl+Enter runs it from anywhere but a field that is neither the
 * card's nor the message box beside it. While that box holds something to send the keys are its
 * own, and only a field of the card's still answers it with them. `run` is null while the action
 * cannot be taken (a question not yet answered): the keys are still kept from an empty box below.
 */
export function usePrimaryShortcut(
  button: RefObject<HTMLElement | null>,
  isActive: boolean,
  run: (() => void) | null,
): void {
  const tabId = useContext(CardTab);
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
      const { target } = event;
      if (isDialogOpen() || isSendingMessage(target)) return;
      const isInCard = isWithin(button.current?.closest('section'), target);
      const isInField = isEditable(target);
      // A field elsewhere, such as another waiting card's, takes the keys itself.
      if (isInField && !isInCard && !isMessageBox(tabId, target)) return;
      const isForBox = holdsMessage(readDraft(tabId)) && !(isInCard && isInField);
      if (isForBox && !isInCard) return;
      event.preventDefault();
      event.stopPropagation();
      // Kept from the card's buttons too, which take the Enter for a press.
      if (!isForBox) action.current?.();
    };
    window.addEventListener('keydown', onKeyDown, { capture: true });
    return () => window.removeEventListener('keydown', onKeyDown, { capture: true });
  }, [isActive, button, tabId]);
}
