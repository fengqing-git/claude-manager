import { useEffect } from 'react';
import type { InstanceId } from '@/ipc/types';

/** The accounts whose move sheet is open: it tells how the move ended, so no toast does. */
const open = new Set<InstanceId>();

export function isMoveSheetOpen(instance: InstanceId): boolean {
  return open.has(instance);
}

export function useOpenMoveSheet(instance: InstanceId, isOpen: boolean): void {
  useEffect(() => {
    if (!isOpen) return;
    open.add(instance);
    return () => void open.delete(instance);
  }, [instance, isOpen]);
}
