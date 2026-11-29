import { isAppShortcut } from '@/app/shortcuts';
import { isWindows } from '@/lib/platform';

/** Claude Code reads ESC CR as a newline inside its prompt. */
export const SHIFT_ENTER_SEQUENCE = '\x1b\r';

/** `copy`: the selection goes to the clipboard, and the next Ctrl+C interrupts again. */
export type KeyDecision = 'terminal' | 'app' | 'copy' | { send: string };

type TerminalKey = Pick<
  KeyboardEvent,
  'type' | 'key' | 'code' | 'metaKey' | 'shiftKey' | 'altKey' | 'ctrlKey'
>;

/**
 * Decides who handles a key while the terminal has focus. On macOS, ⌘ combinations belong to
 * the app (tabs, find, font size) and to the system (copy, paste); everything else, Option
 * included, goes to the program in the terminal. On Windows the program keeps Ctrl with a
 * letter, as in Windows Terminal: the app takes only its own shortcuts, Ctrl+Shift+C copies,
 * Ctrl+V and Ctrl+Shift+V paste, and Ctrl+C copies while text is selected, else interrupts.
 */
export function routeKey(event: TerminalKey, hasSelection = false): KeyDecision {
  if (isWindows()) {
    const decision = windowsDecision(event, hasSelection);
    if (decision) return decision;
  } else if (event.metaKey) {
    return 'app';
  }
  if (
    event.type === 'keydown' &&
    event.key === 'Enter' &&
    event.shiftKey &&
    !event.altKey &&
    !event.ctrlKey
  ) {
    return { send: SHIFT_ENTER_SEQUENCE };
  }
  return 'terminal';
}

function windowsDecision(event: TerminalKey, hasSelection: boolean): KeyDecision | null {
  // Keys without Ctrl or Alt, F3 included, are the program's; Ctrl+Alt is AltGr typing.
  if (event.ctrlKey === event.altKey || event.metaKey) return null;
  if (event.ctrlKey && event.code === 'KeyC' && (event.shiftKey || hasSelection)) {
    return event.type === 'keydown' ? 'copy' : 'app';
  }
  // The webview pastes into the terminal, which hands the text to the program.
  if (event.ctrlKey && event.code === 'KeyV') return 'app';
  return isAppShortcut(event) ? 'app' : null;
}
