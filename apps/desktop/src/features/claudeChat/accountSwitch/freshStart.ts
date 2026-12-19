import { useTerminalStore } from '@/features/terminal/terminalStore';
import { leaveHandover } from '../branch/handover';
import { engineOption } from '../engine/engineControl';
import { launchForSession } from '../worktree/worktreeLaunch';

/**
 * Opens a new conversation beside the tab, in its account and folder and with its sign-in, with
 * `text` waiting in the box, unsent: a fresh session, which no other account started.
 */
export function startFresh(tabId: string, text: string): string | null {
  const terminal = useTerminalStore.getState();
  const tab = terminal.tabs[tabId];
  if (!tab) return null;
  const opened = terminal.openTab(tab.slot, 'claude', tab.cwd, {
    chat: true,
    after: tabId,
    ...launchForSession(tabId),
    ...engineOption(tabId),
  });
  leaveHandover(opened, { text, saved: null, waiting: [], files: [] });
  return opened;
}
