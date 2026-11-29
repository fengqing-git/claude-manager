import { useChatStore } from '@/features/claudeChat/chatStore';
import { heldTabIds } from './chatHosts';
import { flushHostRecords, hostRecordOf, patchHostRecord } from './hostRecord';
import { promoteAttach } from './hostRestore';
import { currentTabRecord } from './tabRecord';
import { useTerminalStore } from './terminalStore';

/**
 * Keeps each held chat tab's part of its host's record in step with the tab: its place, title,
 * conversation and view. A tab that leaves the window without being closed (the app quits)
 * has what waited saved at once.
 */
export function keepTabRecords(): () => void {
  const gone = new Set<string>();
  const sync = () => {
    let isLeaving = false;
    for (const tabId of heldTabIds()) {
      const record = currentTabRecord(tabId);
      if (!record) {
        if (!gone.has(tabId)) isLeaving = true;
        gone.add(tabId);
        continue;
      }
      gone.delete(tabId);
      if (JSON.stringify(record) !== JSON.stringify(hostRecordOf(tabId)?.tab)) {
        void patchHostRecord(tabId, 'tab', record);
      }
    }
    if (isLeaving) void flushHostRecords();
  };
  const stopTabs = useTerminalStore.subscribe((state, previous) => {
    if (state.active !== previous.active) {
      for (const id of Object.values(state.active)) if (id) promoteAttach(id);
    }
    sync();
  });
  const stopChats = useChatStore.subscribe((state, previous) => {
    if (heldTabIds().some((id) => state.chats[id]?.pane !== previous.chats[id]?.pane)) sync();
  });
  return () => {
    stopTabs();
    stopChats();
  };
}
