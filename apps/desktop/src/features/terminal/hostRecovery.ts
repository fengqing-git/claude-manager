// What the daemon says of a chat tab's conversation it is rebuilding, or gave up rebuilding
// (`ChatHost.recovery`, docs/daemon-chat/stage2.md 執行者當掉後的重建), kept per tab. A stopped
// one stays after its host ends, until the tab carries on in a host that has none.
import { create } from 'zustand';
import type { ChatHostRecovery } from '@/ipc/types';
import { onHeldHostChange } from './chatHosts';

interface HostRecoveries {
  tabs: Record<string, ChatHostRecovery>;
}

export const useHostRecoveries = create<HostRecoveries>(() => ({ tabs: {} }));

onHeldHostChange((tabId, host) => {
  const { tabs } = useHostRecoveries.getState();
  const recovery = host.recovery;
  if (recovery) {
    useHostRecoveries.setState({ tabs: { ...tabs, [tabId]: recovery } });
  } else if (tabs[tabId]) {
    const { [tabId]: _over, ...rest } = tabs;
    useHostRecoveries.setState({ tabs: rest });
  }
});

/** The tab's conversation being rebuilt, or stopped after too many; null otherwise. */
export function useHostRecovery(tabId: string): ChatHostRecovery | null {
  return useHostRecoveries((state) => state.tabs[tabId] ?? null);
}
