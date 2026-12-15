import { useMemo } from 'react';
import { useInstalledPlugins as useInstalledList } from '@/features/plugins/installed/usePlugins';
import type { InstalledPlugin } from '../types';

/**
 * What this computer has installed, which alone says whether a plugin is 「已安裝」: the store's
 * own `installed` and `mine` are only what it last heard. The same list as the 已安裝 page's, so
 * the store's buttons, that page and the sidebar's count change together.
 */
export function useInstalledPlugins() {
  const { data, isFetched } = useInstalledList();
  return useMemo(() => {
    const bySlug = new Map<string, InstalledPlugin>();
    for (const plugin of data?.plugins ?? []) bySlug.set(plugin.slug, plugin);
    return {
      list: data?.plugins ?? [],
      find: (slug: string, id?: string): InstalledPlugin | undefined =>
        bySlug.get(slug) ?? data?.plugins.find((plugin) => plugin.id === id),
      updates: (data?.plugins ?? []).filter((plugin) => plugin.update !== null).length,
      autoUpdate: data?.autoUpdate ?? false,
      isLoaded: data !== undefined || isFetched,
    };
  }, [data, isFetched]);
}
