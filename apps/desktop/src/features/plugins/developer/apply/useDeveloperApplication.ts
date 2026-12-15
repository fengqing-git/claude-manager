import { useQuery, useQueryClient } from '@tanstack/react-query';
import { useDaemon } from '@/ipc/DaemonProvider';
import { toApiError } from '@/ipc/errors';
import type { DeveloperApplicationState } from '@/ipc/types';
import { devKeys } from '../devKeys';
import { useRefetchOnFocus } from '../useRefetchOnFocus';

/** Asking again won't help until the person or the store does something. */
const FINAL = new Set(['auth_required', 'store_closed', 'store_suspended', 'rate_limited']);

/** How often an application waiting for the store is read again while the page shows it. */
export const WAITING_EVERY = 60_000;

/** The store's staff have yet to answer, or said yes before developer mode heard it. */
export function isWaiting(state: DeveloperApplicationState | undefined): boolean {
  if (!state) return false;
  const answer = state.application?.state;
  return state.developer !== null || answer === 'pending' || answer === 'approved';
}

/**
 * The member's newest application to be a developer. It lives at the store, so it is read
 * whenever shown; while it waits, also every minute and whenever the person comes back to the
 * window. Once the store says yes, developer mode is asked again, which then shows its page.
 */
export function useDeveloperApplication(member: string | undefined) {
  const client = useDaemon();
  const cache = useQueryClient();
  const query = useQuery({
    queryKey: devKeys.application(member ?? ''),
    queryFn: async () => {
      const state = await client.call('developer.application', null);
      if (state.developer !== null) {
        void cache.invalidateQueries({ queryKey: devKeys.status, exact: true });
      }
      return state;
    },
    enabled: member !== undefined,
    staleTime: 0,
    refetchOnMount: 'always',
    refetchInterval: (current) => (isWaiting(current.state.data) ? WAITING_EVERY : false),
    retry: (failures, error) => failures < 1 && !FINAL.has(toApiError(error).code),
  });
  useRefetchOnFocus(query.refetch, isWaiting(query.data));
  return query;
}
