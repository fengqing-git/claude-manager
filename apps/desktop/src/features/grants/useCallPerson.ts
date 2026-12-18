import { useCallback } from 'react';
import { useHost } from '@/ipc/DaemonProvider';
import { isPageInactive, isPageUnseen } from '@/lib/pageVisibility';

/**
 * Makes sure the person sees the window: one that is hidden or minimized comes to the front, one
 * that is only behind another asks to be looked at and leaves them where they are.
 */
export function useCallPerson(): () => Promise<void> {
  const host = useHost();
  return useCallback(async () => {
    if (isPageUnseen()) await host.showWindow();
    else if (isPageInactive()) await host.requestAttention();
  }, [host]);
}
