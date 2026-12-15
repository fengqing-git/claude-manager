import { type InfiniteData, useQuery, useQueryClient } from '@tanstack/react-query';
import { useMemo } from 'react';
import { currentLanguage } from '@/i18n';
import { useDaemon } from '@/ipc/DaemonProvider';
import { toApiError } from '@/ipc/errors';
import type { StoreCatalog, StoreListing } from '../types';
import { storeKeys } from './storeKeys';

export function usePluginPage(slug: string, isEnabled = true) {
  const client = useDaemon();
  const language = currentLanguage();
  return useQuery({
    queryKey: storeKeys.plugin(slug, language),
    queryFn: () => client.call('store.plugin', { slug, language }),
    enabled: isEnabled,
    staleTime: 5 * 60_000,
    gcTime: 10 * 60_000,
    retry: (failures, error) => failures < 1 && toApiError(error).code === 'server_unreachable',
  });
}

/**
 * The plugin as the list last showed it, so its page can stand up its head at once while the
 * rest of the page is on its way.
 */
export function useListedPlugin(slug: string): StoreListing | undefined {
  const queryClient = useQueryClient();
  return useMemo(() => {
    const lists = queryClient.getQueriesData<InfiniteData<StoreCatalog>>({
      queryKey: [...storeKeys.all, 'catalog'],
    });
    for (const [, data] of lists) {
      for (const page of data?.pages ?? []) {
        const found = page.items.find((item) => item.slug === slug);
        if (found) return found;
      }
    }
    return undefined;
  }, [queryClient, slug]);
}
