import { useQuery, useQueryClient } from '@tanstack/react-query';
import { useCallback, useState } from 'react';
import { useDaemon } from '@/ipc/DaemonProvider';
import { toApiError } from '@/ipc/errors';
import type { ApiError, CreatedDeveloperKey, DeveloperKey, NewDeveloperKey } from '@/ipc/types';
import { devKeys } from '../devKeys';
import { useRefetchOnFocus } from '../useRefetchOnFocus';

/** Asking again won't help until the person or the store does something. */
const FINAL = new Set(['auth_required', 'store_closed', 'not_developer', 'rate_limited']);

/**
 * The developer's keys as the store lists them, never a key itself. Claude Code may use or
 * revoke one meanwhile, so the list is read whenever shown and whenever the person comes back.
 */
export function useDeveloperKeys(member: string | undefined) {
  const client = useDaemon();
  const query = useQuery({
    queryKey: devKeys.keys(member ?? ''),
    queryFn: () => client.call('developer.keys', null),
    enabled: member !== undefined,
    staleTime: 0,
    refetchOnMount: 'always',
    retry: (failures, error) => failures < 1 && !FINAL.has(toApiError(error).code),
  });
  useRefetchOnFocus(query.refetch, member !== undefined);
  return query;
}

/** Puts a key the store just answered with into the list, in place of the one it was. */
export function useUpdateKeyList(member: string) {
  const cache = useQueryClient();
  return useCallback(
    (key: DeveloperKey) => {
      const list = devKeys.keys(member);
      if (!cache.getQueryData(list)) {
        void cache.invalidateQueries({ queryKey: list });
        return;
      }
      cache.setQueryData<DeveloperKey[]>(list, (keys = []) =>
        keys.some((known) => known.id === key.id)
          ? keys.map((known) => (known.id === key.id ? key : known))
          : [key, ...keys],
      );
    },
    [cache, member],
  );
}

/**
 * `developer.createKey`, called straight through the client: its answer is the only one that
 * holds the key itself, and a mutation would keep it in React Query's cache long after the
 * sheet that shows it once has closed. Only the listed key goes into the list.
 */
export function useCreateKey(member: string) {
  const client = useDaemon();
  const updateList = useUpdateKeyList(member);
  const [isPending, setPending] = useState(false);
  const [error, setError] = useState<ApiError | null>(null);

  const create = useCallback(
    async (params: NewDeveloperKey): Promise<CreatedDeveloperKey | null> => {
      setPending(true);
      setError(null);
      try {
        const created = await client.call('developer.createKey', params);
        updateList(created.key);
        return created;
      } catch (failure) {
        setError(toApiError(failure));
        return null;
      } finally {
        setPending(false);
      }
    },
    [client, updateList],
  );

  return { create, isPending, error, clearError: useCallback(() => setError(null), []) };
}
