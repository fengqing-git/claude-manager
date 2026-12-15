import { keepPreviousData, useInfiniteQuery } from '@tanstack/react-query';
import { useMemo } from 'react';
import { currentLanguage } from '@/i18n';
import { useDaemon } from '@/ipc/DaemonProvider';
import { toApiError } from '@/ipc/errors';
import type { StoreListing } from '../types';
import { type CatalogFilter, storeKeys } from './storeKeys';

/** A plugin whose install count changed while paging can come twice; the first one stays. */
export function uniqueBySlug(items: readonly StoreListing[]): StoreListing[] {
  const seen = new Set<string>();
  return items.filter((item) => {
    if (seen.has(item.slug)) return false;
    seen.add(item.slug);
    return true;
  });
}

/** Failures worth one more try: the store answered nothing, or not yet. */
function isPassing(error: unknown): boolean {
  const { code } = toApiError(error);
  return code === 'server_unreachable' || code === 'internal';
}

/**
 * The store's list, a page of 24 at a time, in the app's language and the order chosen. A new
 * search or order keeps the plugins shown until its own answer comes, so the grid never blinks
 * empty; another order starts again from the first page.
 */
export function useCatalog(filter: CatalogFilter, isEnabled = true) {
  const client = useDaemon();
  const language = currentLanguage();
  const query = useInfiniteQuery({
    queryKey: storeKeys.catalog(filter, language),
    queryFn: ({ pageParam }) =>
      client.call('store.catalog', {
        q: filter.q || undefined,
        category: filter.category ?? undefined,
        sort: filter.sort,
        cursor: pageParam ?? undefined,
        language,
      }),
    initialPageParam: null as string | null,
    getNextPageParam: (page) => page.next,
    enabled: isEnabled,
    placeholderData: keepPreviousData,
    staleTime: 5 * 60_000,
    gcTime: 10 * 60_000,
    retry: (failures, error) => failures < 1 && isPassing(error),
  });
  const pages = query.data?.pages;
  const items = useMemo(() => uniqueBySlug(pages?.flatMap((page) => page.items) ?? []), [pages]);
  const first = pages?.[0];
  return {
    items,
    featured: first?.featured ?? [],
    total: first?.total ?? 0,
    error: query.error,
    isPending: query.isPending,
    isError: query.isError && pages === undefined,
    isPlaceholder: query.isPlaceholderData,
    /** Its own answer is in, not the one before still showing, and has nothing. */
    isEmpty: pages !== undefined && !query.isPlaceholderData && items.length === 0,
    hasNextPage: query.hasNextPage,
    isFetchingNextPage: query.isFetchingNextPage,
    nextPageError: query.isFetchNextPageError ? query.error : null,
    fetchNextPage: query.fetchNextPage,
    refetch: query.refetch,
  };
}

/**
 * Whether the store has no plugins at all. A search or a category that finds nothing can't tell,
 * so the whole list is asked for then, which also has it ready for the way back.
 */
export function useIsStoreEmpty(
  catalog: ReturnType<typeof useCatalog>,
  sort: CatalogFilter['sort'],
): boolean {
  const everything = useCatalog({ q: '', category: null, sort }, catalog.isEmpty);
  return catalog.items.length === 0 && everything.isEmpty;
}
