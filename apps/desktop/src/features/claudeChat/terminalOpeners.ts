// Where a conversation's terminal shows when it is not a tab's own pane: a 駕駛員 conversation on the
// 協作 page turns to its lead's terminal in its own place. Every "show the terminal" of the chat (a
// card that moved there, a command that draws there, the MCP panel's link) asks here first.
import { useEffect } from 'react';

/** By conversation key, the views that show it, the latest last. */
const openers = new Map<string, Array<() => void>>();

/** Shows `chatKey`'s terminal its own way; false when it has none and the tab's pane is meant. */
export function openTerminalElsewhere(chatKey: string): boolean {
  const open = openers.get(chatKey)?.at(-1);
  if (!open) return false;
  open();
  return true;
}

/** While mounted, `chatKey`'s terminal opens with `open`; the view mounted last wins. */
export function useTerminalOpener(chatKey: string, open: () => void): void {
  useEffect(() => {
    openers.set(chatKey, [...(openers.get(chatKey) ?? []), open]);
    return () => {
      const left = (openers.get(chatKey) ?? []).filter((one) => one !== open);
      if (left.length > 0) openers.set(chatKey, left);
      else openers.delete(chatKey);
    };
  }, [chatKey, open]);
}
