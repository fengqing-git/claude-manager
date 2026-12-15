import { isStoreCategory, type StoreCategory } from './types';

export type StoreTab = 'explore' | 'installed';

/** What the store page shows, kept in its address so 「返回」 finds the same list. */
export interface StoreSearch {
  q: string;
  category: StoreCategory | null;
  tab: StoreTab;
}

export interface StoreSearchInput {
  q?: string;
  category?: string;
  tab?: string;
}

export function parseStoreSearch(raw: {
  q?: unknown;
  category?: unknown;
  tab?: unknown;
}): StoreSearch {
  return {
    q: typeof raw.q === 'string' ? raw.q.slice(0, 100) : '',
    category: isStoreCategory(raw.category) ? raw.category : null,
    tab: raw.tab === 'installed' ? 'installed' : 'explore',
  };
}

/** The address's part for a search, leaving out what is as it starts. */
export function storeSearchInput(search: StoreSearch): StoreSearchInput {
  return {
    ...(search.q ? { q: search.q } : {}),
    ...(search.category ? { category: search.category } : {}),
    ...(search.tab === 'installed' ? { tab: search.tab } : {}),
  };
}

let remembered: StoreSearch = { q: '', category: null, tab: 'explore' };

/** Keeps the list a plugin's page was opened from, for its 「應用商店」 button. */
export function rememberStoreSearch(search: StoreSearch): void {
  remembered = search;
}

export function lastStoreSearch(): StoreSearchInput {
  return storeSearchInput(remembered);
}
