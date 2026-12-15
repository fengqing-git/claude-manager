import { useQuery } from '@tanstack/react-query';
import { currentLanguage } from '@/i18n';
import { useDaemon } from '@/ipc/DaemonProvider';
import { storeKeys } from './storeKeys';

/**
 * What changed in `version` of a plugin, as its publisher wrote it, in the app's language or
 * the closest one. `null` when they wrote nothing, or the store can't say: an update needs no
 * notes, so nothing here is an error.
 */
export function useReleaseNotes(slug: string, version: string | null) {
  const client = useDaemon();
  const language = currentLanguage();
  const query = useQuery({
    queryKey: storeKeys.releaseNotes(slug, version ?? '', language),
    queryFn: () => client.call('store.releaseNotes', { slug, version: version ?? '', language }),
    enabled: version !== null,
    staleTime: 10 * 60_000,
    gcTime: 30 * 60_000,
    retry: false,
  });
  return {
    notes: query.data?.notes ?? null,
    isPending: version !== null && query.isPending,
  };
}
