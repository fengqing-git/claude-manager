import { useQuery, useQueryClient } from '@tanstack/react-query';
import { useDaemon, useDaemonEvents } from '@/ipc/DaemonProvider';
import type { DevStatus } from '@/ipc/types';
import { devKeys } from './devKeys';

/**
 * Developer mode on this computer, kept current by `plugin.devChanged`. A background service
 * that doesn't know developer mode answers with an error, and nothing of it shows.
 */
export function useDevStatus() {
  const client = useDaemon();
  const cache = useQueryClient();
  useDaemonEvents((event) => {
    if (event.event === 'plugin.devChanged') {
      // An answer still on its way is older than this event.
      void cache.cancelQueries({ queryKey: devKeys.status, exact: true }, { revert: false });
      cache.setQueryData(devKeys.status, event.data);
    } else if (event.event === 'snapshot') {
      void cache.invalidateQueries({ queryKey: devKeys.status, exact: true });
    }
  });
  return useQuery({
    queryKey: devKeys.status,
    queryFn: () => client.call('plugin.devStatus', null),
    retry: false,
  });
}

/** Whether developer mode is on here; off until the background service says otherwise. */
export function useIsDevMode(): boolean {
  return useDevStatus().data?.enabled ?? false;
}

/** 「設定 › 開發者」 is there for developers, and for as long as developer mode stays on. */
export function offersDevMode(status: DevStatus | undefined): boolean {
  return status !== undefined && (status.access === 'developer' || status.enabled);
}
