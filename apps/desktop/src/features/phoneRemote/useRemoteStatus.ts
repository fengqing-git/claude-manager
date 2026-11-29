import { type QueryClient, useQuery, useQueryClient } from '@tanstack/react-query';
import { useDaemon, useDaemonEvents } from '@/ipc/DaemonProvider';
import type { PairedPhone, RemoteStatus } from '@/ipc/types';

/** Cache keys of phone remote control; `remote.changed` keeps the status current while shown. */
export const remoteKeys = {
  status: ['remote', 'status'] as const,
  /** What a phone did lately: read whenever its sheet opens, as the audit log sends no event. */
  activity: (phone: string) => ['remote', 'activity', phone] as const,
};

/** Puts one phone as the daemon answered it into the cached status. */
export function writePhone(cache: QueryClient, phone: PairedPhone): void {
  cache.setQueryData<RemoteStatus>(
    remoteKeys.status,
    (status) =>
      status && {
        ...status,
        phones: status.phones.map((known) => (known.id === phone.id ? phone : known)),
      },
  );
}

/**
 * The switch, the relay connection, the paired phones and the pairing under way. The snapshot
 * a connection starts with leaves it out, so it is read on every mount and after each
 * reconnection, and `remote.changed` replaces it whole in between.
 */
export function useRemoteStatus() {
  const client = useDaemon();
  const cache = useQueryClient();
  useDaemonEvents((event) => {
    if (event.event === 'remote.changed') {
      // An answer still on its way is older than this event.
      void cache.cancelQueries({ queryKey: remoteKeys.status, exact: true }, { revert: false });
      cache.setQueryData(remoteKeys.status, event.data);
    } else if (event.event === 'snapshot') {
      void cache.invalidateQueries({ queryKey: remoteKeys.status, exact: true });
    }
  });
  return useQuery({
    queryKey: remoteKeys.status,
    queryFn: () => client.call('remote.status', null),
    refetchOnMount: 'always',
  });
}
