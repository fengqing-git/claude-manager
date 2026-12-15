import { useQuery, useQueryClient } from '@tanstack/react-query';
import { useCallback } from 'react';
import { useDaemon } from '@/ipc/DaemonProvider';
import { devKeys } from '../devKeys';
import { begunAgain, cleared, type LogBook, withAnswer } from './logLines';

/** How often the log is asked for new lines while it is on screen. */
export const FOLLOW_MS = 1000;

/** A plugin's log as the developer page follows it. */
export interface DevLogsFeed {
  /** Undefined until the first answer. */
  book: LogBook | undefined;
  error: Error | null;
  retry: () => void;
  /** Empties the screen; lines written after it still come in. */
  clear: () => void;
}

/**
 * Follows a plugin's log while `isActive`: the newest lines first, then each second the lines
 * written after them. What was followed stays a while, so coming back to it carries on.
 */
export function useDevLogs(plugin: string, isActive: boolean): DevLogsFeed {
  const client = useDaemon();
  const queryClient = useQueryClient();
  const query = useQuery({
    queryKey: devKeys.logs(plugin),
    queryFn: async () => {
      const key = devKeys.logs(plugin);
      const read = (after?: number) =>
        client.call('plugin.devLogs', after === undefined ? { plugin } : { plugin, after });
      const after = queryClient.getQueryData<LogBook>(key)?.last || undefined;
      const answer = await read(after);
      if (after !== undefined && answer.last < after) {
        // The background service started again, and its count with it.
        const fresh = begunAgain(queryClient.getQueryData<LogBook>(key));
        return withAnswer(fresh, await read(), undefined);
      }
      // As the book is now: the screen may have been cleared while the answer was on its way.
      return withAnswer(queryClient.getQueryData<LogBook>(key), answer, after);
    },
    enabled: isActive,
    // A log that could not be read at all waits for 「重試」 instead of asking every second.
    refetchInterval: ({ state }) =>
      state.status === 'error' && state.data === undefined ? false : FOLLOW_MS,
    staleTime: 0,
    gcTime: 5 * 60_000,
    retry: false,
    structuralSharing: false,
  });
  const { refetch } = query;
  const retry = useCallback(() => void refetch(), [refetch]);
  const clear = useCallback(() => {
    queryClient.setQueryData<LogBook>(devKeys.logs(plugin), (book) => book && cleared(book));
  }, [plugin, queryClient]);
  return { book: query.data, error: query.error, retry, clear };
}
