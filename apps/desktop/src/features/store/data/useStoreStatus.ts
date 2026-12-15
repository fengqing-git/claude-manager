import { useQuery, useQueryClient } from '@tanstack/react-query';
import { useEffect } from 'react';
import { useDaemon } from '@/ipc/DaemonProvider';
import type { StoreStatus } from '../types';
import { storeKeys } from './storeKeys';

const CLOSED: StoreStatus = { open: false, installable: false };

/**
 * Whether the store is open to this member. Closed until the background service says
 * otherwise, and it keeps its last answer when the store cannot be reached.
 */
export function useStoreStatus(): StoreStatus & { isKnown: boolean } {
  const client = useDaemon();
  const queryClient = useQueryClient();
  useEffect(
    () =>
      client.subscribe((event) => {
        if (event.event === 'store.changed') queryClient.setQueryData(storeKeys.status, event.data);
      }),
    [client, queryClient],
  );
  const { data, isFetched } = useQuery({
    queryKey: storeKeys.status,
    queryFn: () => client.call('store.status', null),
    retry: false,
  });
  return { ...(data ?? CLOSED), isKnown: data !== undefined || isFetched };
}
