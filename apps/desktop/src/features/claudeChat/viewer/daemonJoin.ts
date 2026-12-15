// One `claude` for one conversation (`docs/daemon-chat/stage2.md`, 一段對話一個程序): a tab
// opened on a conversation the daemon's runner already runs, one a phone started, one a plugin
// opened or one a closed tab gave back, watches that runner in its own host, whatever the engine
// switch says, and never starts a second `claude` on it. The tab's record goes into that host, so
// it comes back as this tab after a relaunch; one the phone started or a plugin opened remembers
// whose it was, and goes back to them on close.
import { holdChatHost, isRoleRunning, tabOfHost } from '@/features/terminal/chatHosts';
import { patchHostRecord } from '@/features/terminal/hostRecord';
import { isMadeForPhone } from '@/features/terminal/phoneHandBack';
import { madeForPlugin } from '@/features/terminal/pluginHandBack';
import { closeTab } from '@/features/terminal/tabActions';
import { currentTabRecord } from '@/features/terminal/tabRecord';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { DaemonClient } from '@/ipc/client';
import type { ChatHost } from '@/ipc/types';
import { type StartClient, watchDaemonHost } from './daemonStart';

/** Whether the daemon's runner runs `session` in `host` now, or will again once rebuilt. */
export function runsConversation(host: ChatHost, session: string): boolean {
  if (host.engine !== 'daemon' || host.state.kind !== 'live') return false;
  if (host.chat?.session !== session.toLowerCase()) return false;
  return (
    host.terminal === null || isRoleRunning(host.terminal) || host.recovery?.state === 'rebuilding'
  );
}

/**
 * The host whose daemon runner runs `session` now; null when none does, or when that can't be
 * said (the tab then starts as before, and the daemon still refuses a second `claude`).
 */
export async function runningHostOf(
  client: Pick<DaemonClient, 'call'>,
  session: string,
  instance?: string,
): Promise<ChatHost | null> {
  try {
    const hosts = await client.call('chatHost.list', instance ? { instance } : {});
    const ofAccount = (host: ChatHost) => instance === undefined || host.instance === instance;
    return hosts.find((host) => ofAccount(host) && runsConversation(host, session)) ?? null;
  } catch {
    return null;
  }
}

/** How a tab came to a conversation the daemon runs. */
export type Joined = 'joined' | 'shownElsewhere';

/**
 * Puts `tabId` on `host`, whose runner runs the conversation the tab was opened on: the tab
 * takes the host over and watches it. When another tab of this window already does, that one
 * comes on screen and this one closes instead.
 */
export async function joinRunningHost(
  tabId: string,
  client: StartClient,
  host: ChatHost,
): Promise<Joined> {
  const terminal = useTerminalStore.getState();
  const holder = tabOfHost(host.id);
  if (holder !== null && holder !== tabId && terminal.tabs[holder]) {
    const { slot } = terminal.tabs[holder];
    terminal.activateTab(slot, holder);
    closeTab(tabId);
    return 'shownElsewhere';
  }
  holdChatHost(tabId, host, client as DaemonClient);
  const plugin = madeForPlugin(host.record);
  if (isMadeForPhone(host.record)) void patchHostRecord(tabId, 'origin', 'phone');
  else if (plugin) {
    void patchHostRecord(tabId, 'origin', 'plugin');
    void patchHostRecord(tabId, 'plugin', plugin);
  }
  const record = currentTabRecord(tabId);
  if (record) void patchHostRecord(tabId, 'tab', record, { immediate: true });
  await watchDaemonHost(tabId, client, host);
  return 'joined';
}
