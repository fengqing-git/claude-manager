// How a find's jump reaches what is folded: the transcript names the item it jumped into, each part
// of a row says which items it draws, and whatever folds inside one of them opens.
import { createContext, useContext, useState } from 'react';
import type { FindReveal } from './findStore';

/** The latest jump of the open find, in the transcript drawn; null elsewhere. */
export const FindRevealContext = createContext<FindReveal | null>(null);

/** The items the part of a row around it draws. */
export const FindScopeContext = createContext<readonly string[] | null>(null);

/**
 * The serial of the latest jump into one of `ids` (by default, the items of the part around the
 * caller), or 0 when the latest jump went elsewhere.
 */
export function useFindReveal(ids?: string | readonly string[]): number {
  const reveal = useContext(FindRevealContext);
  const scope = useContext(FindScopeContext);
  if (!reveal) return 0;
  const own = ids === undefined ? scope : typeof ids === 'string' ? [ids] : ids;
  return own?.includes(reveal.itemId) ? reveal.serial : 0;
}

/**
 * Calls `open` while rendering, once per jump into the caller's items, so what was folded is drawn
 * in the very commit that brings the match into view. It stays open after the find moves on.
 * `open` must only set the caller's own state.
 */
export function useOpenOnFind(open: () => void, ids?: string | readonly string[]): void {
  const serial = useFindReveal(ids);
  const [handled, setHandled] = useState(0);
  if (serial !== handled) {
    setHandled(serial);
    if (serial !== 0) open();
  }
}
