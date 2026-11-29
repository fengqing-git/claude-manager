import type { ISearchOptions } from '@xterm/addon-search';
import { entries } from './terminalEntries';

export interface SearchResult {
  index: number;
  count: number;
}

/** Finds text in the tab's scrollback; returns where the match is among all matches. */
export function findInTerminal(
  tabId: string,
  query: string,
  direction: 'next' | 'previous',
  decorations: ISearchOptions['decorations'],
): Promise<SearchResult | null> {
  const entry = entries.get(tabId);
  if (!entry || query.length === 0) {
    entry?.search.clearDecorations();
    return Promise.resolve(null);
  }
  return new Promise((resolve) => {
    const subscription = entry.search.onDidChangeResults(({ resultIndex, resultCount }) => {
      subscription.dispose();
      resolve({ index: resultIndex, count: resultCount });
    });
    const options: ISearchOptions = { decorations, incremental: direction === 'next' };
    const found =
      direction === 'next'
        ? entry.search.findNext(query, options)
        : entry.search.findPrevious(query, options);
    if (!found) {
      subscription.dispose();
      resolve({ index: -1, count: 0 });
    }
  });
}

export function clearSearch(tabId: string): void {
  const entry = entries.get(tabId);
  entry?.search.clearDecorations();
  entry?.terminal.clearSelection();
}
