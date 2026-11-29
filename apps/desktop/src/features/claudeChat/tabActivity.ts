// The one mark a Claude tab shows on the tab strip: it waits for the person, it works, or a turn
// ended that nobody has seen. Nothing is asked of the CLI: the chat already knows all three.
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { type ChatState, isBusy } from './chatModel';
import { useChatStore } from './chatStore';
import * as daemon from './viewer/daemonChat';
import { isDaemonTab } from './viewer/engineSwitch';

export type TabActivity = 'waiting' | 'working' | 'unseen';

function isWaiting(chat: ChatState): boolean {
  if (chat.attention !== null) return true;
  // Cards that wait are the newest rows: looking from the end finds them first.
  for (let index = chat.items.length - 1; index >= 0; index -= 1) {
    const item = chat.items[index];
    if (item?.kind === 'request' && item.state === 'pending') return true;
  }
  return false;
}

/** Waiting, then working, then unseen; null unless the chat is active. */
export function tabActivityOf(chat: ChatState | undefined): TabActivity | null {
  if (chat?.phase !== 'active') return null;
  if (isWaiting(chat)) return 'waiting';
  if (isBusy(chat)) return 'working';
  return chat.hasUnseenEnd ? 'unseen' : null;
}

/** The tab's mark. The selected tab of its account never shows the unseen one. */
export function useTabActivity(tabId: string): TabActivity | null {
  const activity = useChatStore((state) => tabActivityOf(state.chats[tabId]));
  const isSelected = useTerminalStore((state) => {
    const slot = state.tabs[tabId]?.slot;
    return slot !== undefined && state.active[slot] === tabId;
  });
  return activity === 'unseen' && isSelected ? null : activity;
}

/** The person has seen the tab since its last turn ended. */
export function markSeen(tabId: string): void {
  if (isDaemonTab(tabId)) daemon.markSeen(tabId);
  else useChatStore.getState().markSeen(tabId);
}
