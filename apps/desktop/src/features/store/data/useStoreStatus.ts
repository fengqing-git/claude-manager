import { useQuery, useQueryClient } from '@tanstack/react-query';
import { useEffect } from 'react';
import { useDaemon } from '@/ipc/DaemonProvider';
import { toApiError } from '@/ipc/errors';
import type { ApiError } from '@/ipc/types';
import type { StoreStatus } from '../types';
import { storeKeys } from './storeKeys';

const CLOSED: StoreStatus = { open: false, installable: false };
/** Until the store has answered, this often: each look has the background service ask it again. */
const LOOK_AGAIN_MS = 60_000;

/** Turned down for good, unlike a question lost with the connection, which is asked again. */
function refusalOf(error: unknown): ApiError | null {
  const refusal = error ? toApiError(error) : null;
  return refusal?.code === 'invalid_request' ? refusal : null;
}

interface StoreStanding extends StoreStatus {
  isKnown: boolean;
  /** Why there will be no answer, as in a window that shows another computer. */
  refusal: ApiError | null;
}

/**
 * Whether the store is open to this member. Closed until the background service says
 * otherwise, and it keeps its last answer when the store cannot be reached.
 */
export function useStoreStatus(): StoreStanding {
  const client = useDaemon();
  const queryClient = useQueryClient();
  useEffect(
    () =>
      client.subscribe((event) => {
        if (event.event === 'store.changed') queryClient.setQueryData(storeKeys.status, event.data);
      }),
    [client, queryClient],
  );
  const { data, error, isFetched } = useQuery({
    queryKey: storeKeys.status,
    queryFn: () => client.call('store.status', null),
    retry: false,
    refetchInterval: ({ state }) =>
      state.data?.isAnswered || refusalOf(state.error) ? false : LOOK_AGAIN_MS,
  });
  return {
    ...(data ?? CLOSED),
    isKnown: data !== undefined || isFetched,
    refusal: data ? null : refusalOf(error),
  };
}
