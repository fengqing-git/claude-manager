import { useQuery } from '@tanstack/react-query';
import { useEffect } from 'react';
import { useDaemon } from '@/ipc/DaemonProvider';
import { toApiError } from '@/ipc/errors';
import { queryKeys } from '@/ipc/queryKeys';

/** Asking again won't help until the person does something. */
const FINAL = new Set(['auth_required', 'rate_limited']);

/**
 * The person's published pages and their allowance. They live on the server, so they are read
 * whenever shown and whenever the person comes back to the window (React Query's own focus
 * check only sees `visibilitychange`, which switching windows in Tauri doesn't fire);
 * `sharePage.changed` reads them again in between.
 */
export function useSharePages() {
  const client = useDaemon();
  const query = useQuery({
    queryKey: queryKeys.sharePages,
    queryFn: () => client.call('sharePage.list', null),
    staleTime: 0,
    refetchOnMount: 'always',
    retry: (failures, error) => failures < 1 && !FINAL.has(toApiError(error).code),
  });
  const { refetch } = query;

  useEffect(() => {
    const look = () => {
      if (document.visibilityState !== 'hidden') void refetch({ cancelRefetch: false });
    };
    window.addEventListener('focus', look);
    document.addEventListener('visibilitychange', look);
    return () => {
      window.removeEventListener('focus', look);
      document.removeEventListener('visibilitychange', look);
    };
  }, [refetch]);

  return query;
}
