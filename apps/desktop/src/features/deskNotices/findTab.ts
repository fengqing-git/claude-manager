import { accountTabHolding, endedTabHolding } from '@/features/claudeChat/history/historyActions';
import { isSameChat } from '@/features/claudeChat/viewer/decode';
import { everyHost } from '@/features/terminal/chatHosts';
import { readHostRecord } from '@/features/terminal/hostRecord';
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { DaemonClient } from '@/ipc/client';
import type { ChatRef } from '@/ipc/types';

/** Past this the window is not putting the tab back. */
export const RETURN_MS = 10_000;

/** The tab the background service keeps for the conversation, which the window puts back. */
async function heldTab(client: DaemonClient, chat: ChatRef): Promise<string | null> {
  try {
    const hosts = await everyHost(client, chat.instance);
    const host = hosts.find((each) => isSameChat(each.chat, chat));
    const tab = host ? readHostRecord(host.record)?.tab : undefined;
    return tab && !tab.isClosing ? tab.id : null;
  } catch {
    return null;
  }
}

/** Whether the window has the tab, or puts it back in time. */
function comesBack(tab: string): Promise<boolean> {
  const isThere = () => useTerminalStore.getState().tabs[tab] !== undefined;
  if (isThere()) return Promise.resolve(true);
  return new Promise((resolve) => {
    const end = (isBack: boolean) => {
      stop();
      clearTimeout(timer);
      resolve(isBack);
    };
    const stop = useTerminalStore.subscribe(() => {
      if (isThere()) end(true);
    });
    const timer = setTimeout(() => end(false), RETURN_MS);
  });
}

/**
 * The account's tab with this conversation, running or ended; null when it has none. As the app
 * starts its tabs come back a moment later: one on its way is waited for, or taking the
 * conversation up would open it twice.
 */
export async function findTab(
  client: DaemonClient,
  slot: number,
  chat: ChatRef,
): Promise<string | null> {
  const open = () => accountTabHolding(slot, chat.session) ?? endedTabHolding(slot, chat.session);
  const tab = open();
  if (tab) return tab;
  const held = await heldTab(client, chat);
  return held && (await comesBack(held)) ? held : open();
}
