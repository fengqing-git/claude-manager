import { useState } from 'react';
import { toApiError } from '@/ipc/errors';
import { useInstanceMutation } from '@/ipc/mutations';
import type { ApiError, InstancePatch, InstanceView } from '@/ipc/types';

/** Applies one setting right away, like System Settings; keeps the last failure to show. */
export function useInstanceUpdate(view: InstanceView) {
  const [error, setError] = useState<ApiError | null>(null);
  const mutation = useInstanceMutation('instance.update', {
    onError: (failure) => setError(toApiError(failure)),
    onSuccess: () => setError(null),
  });
  return {
    apply: (patch: InstancePatch) => mutation.mutate({ id: view.instance.id, patch }),
    applyAsync: (patch: InstancePatch) => mutation.mutateAsync({ id: view.instance.id, patch }),
    isPending: mutation.isPending,
    /** The patch on its way, to show the choice as made before the daemon confirms it. */
    pendingPatch: mutation.isPending ? mutation.variables?.patch : undefined,
    error,
    clearError: () => setError(null),
  };
}
