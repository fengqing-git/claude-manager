import { type ChatTabLaunch, startTab } from '@/features/claudeChat/chatStart';
import type { SessionTarget } from './terminalRegistry';
import type { TerminalTab } from './terminalStore';

export type { ChatTabLaunch } from '@/features/claudeChat/chatStart';

/**
 * Starts a chat tab: its host first, so the background service holds its programs; then its
 * conversation on the daemon's engine, and the terminal pane once `claude` runs there.
 */
export function startChatTab(
  tab: Pick<TerminalTab, 'id' | 'kind' | 'cwd' | 'mode'>,
  target: SessionTarget,
  launch: ChatTabLaunch,
): Promise<void> {
  return startTab(tab, target, launch);
}
