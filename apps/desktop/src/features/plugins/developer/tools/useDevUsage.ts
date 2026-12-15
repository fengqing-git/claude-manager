import { useQuery } from '@tanstack/react-query';
import { useDaemon } from '@/ipc/DaemonProvider';
import { devKeys } from '../devKeys';

/** How often what a plugin did and costs is read again while it is on screen. */
export const USAGE_MS = 2000;

/** What a plugin did and costs, read again while a view of it is shown. */
export function useDevUsage(plugin: string) {
  const client = useDaemon();
  return useQuery({
    queryKey: devKeys.usage(plugin),
    queryFn: () => client.call('plugin.devUsage', { plugin }),
    refetchInterval: ({ state }) =>
      state.status === 'error' && state.data === undefined ? false : USAGE_MS,
    staleTime: 0,
    gcTime: 60_000,
    retry: false,
  });
}
