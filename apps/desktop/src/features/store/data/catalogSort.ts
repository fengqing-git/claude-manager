import { useSyncExternalStore } from 'react';
import type { StoreCatalogSort } from '@/ipc/types';

const KEY = 'cm:store-sort';

/** The orders the store lists in, its own first. */
export const CATALOG_SORTS: readonly StoreCatalogSort[] = ['popular', 'new', 'rating'];
export const DEFAULT_SORT: StoreCatalogSort = 'popular';

const listeners = new Set<() => void>();

function isSort(value: unknown): value is StoreCatalogSort {
  return (CATALOG_SORTS as readonly unknown[]).includes(value);
}

function read(): StoreCatalogSort {
  try {
    const stored = localStorage.getItem(KEY);
    return isSort(stored) ? stored : DEFAULT_SORT;
  } catch {
    return DEFAULT_SORT;
  }
}

let current = typeof localStorage === 'undefined' ? DEFAULT_SORT : read();

function notify(): void {
  for (const listener of listeners) listener();
}

// Another page of the app chose another order.
if (typeof window !== 'undefined') {
  window.addEventListener('storage', (event) => {
    if (event.key !== KEY && event.key !== null) return;
    current = read();
    notify();
  });
}

export function getCatalogSort(): StoreCatalogSort {
  return current;
}

/** The order the person chose for the store's list, kept for the next time it opens. */
export function setCatalogSort(sort: StoreCatalogSort): void {
  current = sort;
  try {
    localStorage.setItem(KEY, sort);
  } catch {
    // Without storage the choice lasts until the window reloads.
  }
  notify();
}

export function useCatalogSort(): StoreCatalogSort {
  return useSyncExternalStore(
    (listener) => {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
    () => current,
    () => DEFAULT_SORT,
  );
}
