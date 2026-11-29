import { useMutationState } from '@tanstack/react-query';
import type { FolderId, InstanceId, SetFolderReadOnly } from '@/ipc/types';

/**
 * Read-only choices still on their way to the daemon, from any screen. A control shows the
 * latest one at once and settles on the daemon's answer; a refused one goes back.
 */
export function usePendingReadOnly() {
  const pending = useMutationState({
    filters: { mutationKey: ['folder.setReadOnly'], status: 'pending' },
    select: (mutation) => mutation.state.variables as SetFolderReadOnly,
  });
  return (folder: FolderId, instance: InstanceId): boolean | undefined =>
    pending.findLast((choice) => choice.id === folder && choice.instance === instance)?.readOnly;
}
