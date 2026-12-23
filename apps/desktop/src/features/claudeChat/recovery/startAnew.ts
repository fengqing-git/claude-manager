// A new conversation in place of one whose record Claude Code cannot find: in the same folder,
// with the same settings. The old one, whatever is left of it, is not touched.
import { closeTab } from '@/features/terminal/tabActions';
import { requestTerminalFocus } from '@/features/terminal/terminalFocus';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { restoreDraft, restoreWaiting, takeDraft } from '../draft/draftStore';
import { engineOption } from '../engine/engineControl';
import { closeWalk } from '../promptHistory/promptWalk';
import { daemonChatOf } from '../viewer/daemonStore';
import { carryLaunchChoice, launchForSession } from '../worktree/worktreeLaunch';
import { waitingWords } from './waitingWords';

/**
 * Starts it right after the tab, with what is in the tab's box. What still waited goes in that box
 * as well, unsent, and the tab closes; when this window does not hold all of it, the tab stays
 * with it.
 */
export function startAnew(tabId: string): string | null {
  const terminal = useTerminalStore.getState();
  const tab = terminal.tabs[tabId];
  if (!tab) return null;
  const origin = document.activeElement;
  // A tab put back after a relaunch does not know what waits in its conversation.
  const chat = daemonChatOf(tabId);
  const waiting = chat ? waitingWords(chat.viewer.queue) : null;
  const id = terminal.openTab(tab.slot, 'claude', tab.cwd, {
    chat: true,
    after: tabId,
    ...(tab.parent ? { parent: tab.parent } : {}),
    ...(tab.mode ? { mode: tab.mode } : {}),
    ...engineOption(tabId),
    ...launchForSession(tabId),
  });
  carryLaunchChoice(tabId, id);
  closeWalk(tabId);
  restoreDraft(id, takeDraft(tabId));
  if (waiting) {
    restoreWaiting(id, waiting);
    closeTab(tabId);
  }
  requestTerminalFocus(id, origin);
  return id;
}
