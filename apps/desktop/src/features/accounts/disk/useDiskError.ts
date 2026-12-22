import { useQueryClient } from '@tanstack/react-query';
import { useCallback } from 'react';
import { toApiError } from '@/ipc/errors';
import { queryKeys } from '@/ipc/queryKeys';
import type { ApiError, InstanceView } from '@/ipc/types';
import { commandOf } from '../accountStatus';

/**
 * Reads a failure about where sandboxes are with its account by name: the daemon may name it by
 * its command (`claude2`), and these sentences put a name in quotes.
 */
export function useDiskError(): (failure: unknown) => ApiError {
  const queryClient = useQueryClient();
  return useCallback(
    (failure) => {
      const error = toApiError(failure);
      const account = error.params?.account;
      const view = queryClient
        .getQueryData<InstanceView[]>(queryKeys.instances)
        ?.find((each) => commandOf(each) === account);
      if (!view) return error;
      return { ...error, params: { ...error.params, account: view.instance.name } };
    },
    [queryClient],
  );
}
