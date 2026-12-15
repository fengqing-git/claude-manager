import type { Language, StoreCatalogSort, StoreCategory } from '@/ipc/types';

export interface CatalogFilter {
  q: string;
  category: StoreCategory | null;
  sort: StoreCatalogSort;
}

export const storeKeys = {
  all: ['store'] as const,
  status: ['store', 'status'] as const,
  catalog: (filter: CatalogFilter, language: Language) =>
    ['store', 'catalog', language, filter.q, filter.category, filter.sort] as const,
  plugin: (slug: string, language: Language) => ['store', 'plugin', slug, language] as const,
  /** A plugin's page in every language, as when its comments change. */
  pluginPages: (slug: string) => ['store', 'plugin', slug] as const,
  /** Every plugin's page, as when its developer's links or picture change. */
  allPluginPages: ['store', 'plugin'] as const,
  publisher: (id: string, language: Language) => ['store', 'publisher', id, language] as const,
  /** A developer's other plugins in every language. */
  publisherPages: (id: string) => ['store', 'publisher', id] as const,
  image: (path: string) => ['store', 'image', path] as const,
  preview: (slug: string, language: Language) => ['store', 'preview', slug, language] as const,
  releaseNotes: (slug: string, version: string, language: Language) =>
    ['store', 'releaseNotes', slug, version, language] as const,
  /** An install under way; `installs` matches them all. */
  install: (slug: string) => ['store', 'install', slug] as const,
  installs: ['store', 'install'] as const,
  installedIcon: (plugin: string) => ['plugin', 'icon', plugin] as const,
};
