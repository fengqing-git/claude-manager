import { useQuery, useQueryClient } from '@tanstack/react-query';
import { useCallback } from 'react';
import { storeKeys } from '@/features/store/data/storeKeys';
import { useDaemon } from '@/ipc/DaemonProvider';
import { toApiError } from '@/ipc/errors';
import type { DeveloperProfile, DeveloperProfileState } from '@/ipc/types';
import { devKeys } from '../devKeys';
import { useRefetchOnFocus } from '../useRefetchOnFocus';

/** Asking again won't help until the person or the store does something. */
const FINAL = new Set(['auth_required', 'store_closed', 'not_developer', 'rate_limited']);

/**
 * The developer and their links and picture as the store keeps them. Claude Code may change
 * them meanwhile, so they are read whenever shown and whenever the person comes back.
 */
export function useDeveloperProfile(member: string | undefined) {
  const client = useDaemon();
  const query = useQuery({
    queryKey: devKeys.profile(member ?? ''),
    queryFn: () => client.call('developer.profile', null),
    enabled: member !== undefined,
    staleTime: 0,
    refetchOnMount: 'always',
    retry: (failures, error) => failures < 1 && !FINAL.has(toApiError(error).code),
  });
  useRefetchOnFocus(query.refetch, member !== undefined);
  return query;
}

/**
 * Keeps the profile the store just answered with, and has the store's pages read the developer
 * again, so their plugin pages show it too.
 */
export function useKeepProfile(member: string) {
  const cache = useQueryClient();
  return useCallback(
    (profile: DeveloperProfile) => {
      const key = devKeys.profile(member);
      const known = cache.getQueryData<DeveloperProfileState>(key);
      if (known) {
        cache.setQueryData<DeveloperProfileState>(key, { ...known, profile });
        void cache.invalidateQueries({ queryKey: storeKeys.publisherPages(known.developer.id) });
      } else {
        void cache.invalidateQueries({ queryKey: key });
      }
      void cache.invalidateQueries({ queryKey: storeKeys.allPluginPages });
    },
    [cache, member],
  );
}
