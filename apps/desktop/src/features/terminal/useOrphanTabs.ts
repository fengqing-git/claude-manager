import { useEffect } from 'react';
import { keepFolderNotes } from '@/features/workspace/currentFolder';
import { useInstances } from '@/ipc/queries';
import { closeAccountTabs } from './tabActions';
import { useTerminalStore } from './terminalStore';
import { useHeldTabs } from './useHeldTabs';

/**
 * Keeps the window's tabs in step with the background service: ends the sessions of tabs whose
 * account was deleted, and puts back the chat tabs it holds (`useHeldTabs`).
 */
export function useOrphanTabs(): void {
  useHeldTabs();
  const { data: instances } = useInstances();
  useEffect(() => {
    if (!instances) return;
    const slots = new Set(instances.map((view) => view.instance.slot));
    const { order } = useTerminalStore.getState();
    for (const [slot, ids] of Object.entries(order)) {
      if (ids.length > 0 && !slots.has(Number(slot))) closeAccountTabs(Number(slot));
    }
    keepFolderNotes(slots);
  }, [instances]);
}
