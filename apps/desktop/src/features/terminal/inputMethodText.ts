import { isWindows } from '@/lib/platform';

/**
 * Types what an input method inserts without composing, such as Chinese punctuation. WebKit
 * inserts it before the keydown (229) of its own key, while xterm 6.0 expects the keydown first:
 * with a key already down, Shift for ：？！, xterm drops the text and never reads it again.
 * WebView2 on Windows sends the keydown first, so it is left to xterm.
 *
 * `element` holds the terminal; `typeText` sends text as typing does. Returns what stops it.
 */
export function inputMethodText(
  element: HTMLElement,
  typeText: (text: string) => void,
): () => void {
  if (isWindows()) return () => {};
  /** A keypress is inserting its own character, which xterm sends from the key. */
  let isFromKeypress = false;
  /** Pending while xterm has yet to read new text from its textarea itself. */
  let pendingRead: number | undefined;
  // Called after xterm's own handler, so this timer runs after the one xterm just set.
  const leaveToXterm = () => {
    window.clearTimeout(pendingRead);
    pendingRead = window.setTimeout(() => {
      pendingRead = undefined;
    }, 0);
  };

  const keypress = () => {
    isFromKeypress = true;
  };
  const keyDownOrUp = () => {
    isFromKeypress = false;
  };
  const input = (event: Event) => {
    const { inputType, data } = event as InputEvent;
    const isKeyText = isFromKeypress;
    isFromKeypress = false;
    if (inputType !== 'insertText' || !data || isKeyText) return;
    // Kept from xterm, which would send it only with no key down.
    event.stopPropagation();
    if (pendingRead === undefined) typeText(data);
  };
  const afterKeydown = (event: KeyboardEvent) => {
    if (event.keyCode === 229) leaveToXterm();
  };

  // Capturing runs before xterm's listeners on its textarea, bubbling after them.
  element.addEventListener('keydown', keyDownOrUp, true);
  element.addEventListener('keypress', keypress, true);
  element.addEventListener('keyup', keyDownOrUp, true);
  element.addEventListener('input', input, true);
  element.addEventListener('keydown', afterKeydown);
  element.addEventListener('compositionend', leaveToXterm);
  return () => {
    window.clearTimeout(pendingRead);
    element.removeEventListener('keydown', keyDownOrUp, true);
    element.removeEventListener('keypress', keypress, true);
    element.removeEventListener('keyup', keyDownOrUp, true);
    element.removeEventListener('input', input, true);
    element.removeEventListener('keydown', afterKeydown);
    element.removeEventListener('compositionend', leaveToXterm);
  };
}
