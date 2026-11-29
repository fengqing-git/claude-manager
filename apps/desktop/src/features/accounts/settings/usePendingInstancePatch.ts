import { useMutationState } from '@tanstack/react-query';
import type { InstanceId, InstancePatch, UpdateInstance } from '@/ipc/types';

/**
 * Account changes still on their way to the daemon, from any screen. A switch shows the
 * latest one at once and settles on the daemon's answer; a refused one goes back.
 */
export function usePendingInstancePatch() {
  const pending = useMutationState({
    filters: { mutationKey: ['instance.update'], status: 'pending' },
    select: (mutation) => mutation.state.variables as UpdateInstance,
  });
  return (instance: InstanceId): InstancePatch =>
    Object.assign(
      {},
      ...pending.filter((update) => update.id === instance).map((update) => update.patch),
    );
}
