import { type RefObject, useEffect } from 'react';
import { escapeChat } from './chatActions';
import { useChatStore } from './chatStore';
import { useHistoryStore } from './history/historyStore';
import { isShown } from './kit/isShown';
import { isMessageBox } from './kit/messageBox';

/** What takes Esc for itself when the key starts inside it. */
const TAKES_ESCAPE =
  '[role="menu"], [role="listbox"], [role="dialog"], [role="alertdialog"], aside';

/**
 * Esc anywhere in the chat panel, as in the CLI: refuses the first waiting permission, else stops
 * the turn (`escapeChat`). Whatever is open handles the key first and marks it handled; this
 * listens on the window, after all of them. A message box other than the tab's own is left out.
 * One only read here (`isReadOnly`), as while another window has it, is let be.
 */
export function useChatEscape(
  tabId: string,
  root: RefObject<HTMLElement | null>,
  isReadOnly = false,
): void {
  useEffect(() => {
    if (isReadOnly) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== 'Escape' || event.repeat || event.defaultPrevented) return;
      if (event.isComposing || event.keyCode === 229) return;
      const panel = root.current;
      if (!panel || !isShown(panel)) return;
      if (useChatStore.getState().chats[tabId]?.pane !== 'chat') return;
      // A past session being read closes on Esc, whichever listener came first.
      if (useHistoryStore.getState().tabs[tabId]?.preview) return;
      const target = event.target instanceof Element ? event.target : null;
      if (!target || (target !== document.body && !panel.contains(target))) return;
      const owner = target.closest(TAKES_ESCAPE);
      if (owner && !owner.contains(panel)) return;
      // A box that writes to someone else, such as a crew task's, keeps Esc to itself.
      if (target instanceof HTMLTextAreaElement && !isMessageBox(tabId, target)) return;
      if (escapeChat(tabId)) event.preventDefault();
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [tabId, root, isReadOnly]);
}
