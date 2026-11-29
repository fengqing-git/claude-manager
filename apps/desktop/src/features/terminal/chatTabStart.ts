import { type ChatTabLaunch, startTab } from '@/features/claudeChat/chatStart';
import type { SessionTarget } from './terminalRegistry';
import type { TerminalTab } from './terminalStore';

export type { ChatTabLaunch } from '@/features/claudeChat/chatStart';

/**
 * Starts a chat tab: its host first, so the background service holds both programs; then its
 * conversation, on the daemon's engine when the switch says so and the daemon takes it, else the
 * bridge and `claude` with its plugin, or plain if there is none. A tab put back whose bridge
 * still runs takes that bridge's word for `claude`'s arguments.
 */
export function startChatTab(
  tab: Pick<TerminalTab, 'id' | 'kind' | 'cwd' | 'mode'>,
  target: SessionTarget,
  launch: ChatTabLaunch,
): Promise<void> {
  return startTab(tab, target, launch);
}
