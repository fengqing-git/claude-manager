import type { TerminalTab } from '@/features/terminal/terminalStore';
import { type BridgeTarget, startChatBridge } from './bridgeSession';
import { logChatTab } from './sessionLog';

/**
 * Starts an ended chat tab's `claude` again, in place: it takes up the session the tab holds (its
 * own once something was said in it, `ownSession.ts`), so it never comes back empty. A tab that
 * holds none goes on under the id its conversation started with, which the bridge finds if the
 * CLI wrote it unheard (in the plain terminal). A resumed session goes back to its worktree by
 * itself; a fork with nothing new in it is made again.
 */
export function reopenChat(
  tab: Pick<TerminalTab, 'id' | 'cwd' | 'resume' | 'fork' | 'mode' | 'worktree' | 'newSession'>,
  target: BridgeTarget,
): Promise<string[]> {
  logChatTab(tab.id, 'reopening a chat tab', { fork: tab.fork === true });
  return startChatBridge(
    tab.id,
    target,
    tab.cwd,
    tab.resume,
    tab.mode,
    tab.resume ? undefined : tab.worktree,
    tab.fork,
    tab.resume ? undefined : tab.newSession,
  );
}
