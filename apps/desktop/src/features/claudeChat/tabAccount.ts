import { useTerminalStore } from '@/features/terminal/terminalStore';
import { useInstanceById, useInstanceBySlot } from '@/ipc/queries';
import type { InstanceView } from '@/ipc/types';
import { useChatStore } from './chatStore';

/** The account whose conversation a tab shows, or one that is no tab's (協作's), by its key. */
export function useTabAccount(tabId: string | undefined): InstanceView | undefined {
  const watched = useChatStore((state) =>
    tabId === undefined ? undefined : state.viewers[tabId]?.viewer.chat.instance,
  );
  const slot = useTerminalStore((state) =>
    tabId === undefined ? undefined : state.tabs[tabId]?.slot,
  );
  const named = useInstanceById(watched);
  const placed = useInstanceBySlot(slot ?? -1);
  return watched ? named : placed;
}
