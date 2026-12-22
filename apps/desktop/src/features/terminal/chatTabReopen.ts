import { restartTab } from '@/features/claudeChat/chatStart';
import { watchDaemonHost } from '@/features/claudeChat/viewer/daemonStart';
import type { ChatHost } from '@/ipc/types';
import { chatHostOf, holdChatHost, isHostUsable, isRoleRunning } from './chatHosts';
import { notifyHostRestored } from './hostRestore';
import { reattachTerminal, type SessionTarget, type TerminalProgram } from './terminalRegistry';
import type { TerminalTab } from './terminalStore';

/** The tab's host as it stands now, when its `claude` still runs there for this app. */
async function runningHost(tabId: string, target: SessionTarget): Promise<ChatHost | null> {
  const held = chatHostOf(tabId);
  if (!held) return null;
  try {
    const hosts = await target.client.call('chatHost.list', { instance: held.instance });
    const now = hosts.find((other) => other.id === held.id);
    if (!now || !isHostUsable(now, target.appVersion) || !isRoleRunning(now.terminal)) return null;
    holdChatHost(tabId, now, target.client);
    return now;
  } catch {
    return null;
  }
}

/**
 * Takes an ended, failed or taken-over chat tab up again. A `claude` the background service still
 * runs for it is watched again, here; otherwise the tab starts over in its host, taking its
 * conversation up where it was, or over from where it is open (`takesOver`).
 */
export async function reopenChatTab(
  tab: TerminalTab,
  target: SessionTarget,
  program: Extract<TerminalProgram, { kind: 'claude' | 'shell' }>,
  takesOver = false,
): Promise<void> {
  const host = await runningHost(tab.id, target);
  if (host) {
    notifyHostRestored(tab.id, host);
    if (host.engine === 'daemon') await watchDaemonHost(tab.id, target.client, host);
    await reattachTerminal(tab.id, target, host.id);
    return;
  }
  await restartTab(tab, target, program, takesOver);
}
