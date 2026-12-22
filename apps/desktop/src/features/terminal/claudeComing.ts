import { useSyncExternalStore } from 'react';
import { chatHostOf, onHeldHostChange } from './chatHosts';

/**
 * Whether a tab's `claude` is still to start in its host, as while the account's conversations are
 * being moved to this computer: until then its terminal has nothing to show.
 */
export function useIsClaudeComing(tabId: string): boolean {
  return useSyncExternalStore(
    (changed) => onHeldHostChange((tab) => tab === tabId && changed()),
    () => chatHostOf(tabId)?.terminal?.state.kind === 'starting',
  );
}
