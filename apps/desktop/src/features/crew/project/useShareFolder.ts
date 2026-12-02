import { useCallback } from 'react';
import { useDialogs } from '@/app/dialogs';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { useDaemon } from '@/ipc/DaemonProvider';
import { toApiError } from '@/ipc/errors';
import type { InstanceId } from '@/ipc/types';

/**
 * Makes sure an account sees a folder already chosen; false when it does not now: sharing more, or
 * replacing shared folders, is the person's call, and the sharing sheet asks.
 */
export function useShareFolder() {
  const client = useDaemon();
  const dialogs = useDialogs();
  const showError = useErrorToast();
  return useCallback(
    async (path: string, account: InstanceId): Promise<boolean> => {
      try {
        const check = await client.call('folder.check', { path, instance: account });
        if (!check.isShared) await client.call('folder.add', { path, instances: [account] });
        return true;
      } catch (error) {
        const refusal = toApiError(error);
        const isOverlap =
          refusal.code === 'folder_inside_shared' || refusal.code === 'folder_contains_shared';
        if (isOverlap) {
          dialogs.open({ kind: 'shareFolder', path, instanceIds: [account], overlap: refusal });
        } else {
          showError(refusal, { instanceId: account });
        }
        return false;
      }
    },
    [client, dialogs, showError],
  );
}
