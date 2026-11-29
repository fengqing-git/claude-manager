import { useState } from 'react';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { useFolderMutation } from '@/ipc/mutations';
import type { FolderView, InstanceId } from '@/ipc/types';
import { usePendingReadOnly } from './usePendingReadOnly';

/**
 * Who may see a folder, and which of them only read it. Changes apply at once: a control
 * moves right away and settles on the daemon's answer.
 */
export function useFolderAccess(folder: FolderView) {
  const showError = useErrorToast();
  const setAccess = useFolderMutation('folder.setAccess', { onError: (error) => showError(error) });
  const setReadOnly = useFolderMutation('folder.setReadOnly', {
    onError: (error) => showError(error),
  });
  const pendingReadOnly = usePendingReadOnly();
  const [pending, setPending] = useState<InstanceId[] | null>(null);
  const access = pending ?? folder.instances;
  const readOnly = access.filter(
    (id) => pendingReadOnly(folder.id, id) ?? folder.readOnly.includes(id),
  );

  return {
    access,
    /** The accounts of `access` that only read the folder. */
    readOnly,
    toggle(instanceId: InstanceId, allowed: boolean) {
      const next = allowed ? [...access, instanceId] : access.filter((id) => id !== instanceId);
      setPending(next);
      setAccess.mutate({ id: folder.id, instances: next }, { onSettled: () => setPending(null) });
    },
    setReadOnly(instanceId: InstanceId, isReadOnly: boolean) {
      setReadOnly.mutate({ id: folder.id, instance: instanceId, readOnly: isReadOnly });
    },
  };
}
