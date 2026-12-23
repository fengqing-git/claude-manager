// Find in the conversation: the bar says what to look for and where to go, the transcript that is
// drawn says what it found. Both meet here, per tab; a tab has a find only while its bar is open.
import { create } from 'zustand';
import type { FindMatch } from './findModel';

/** Typing pauses this long before the conversation is searched, and so does its growth. */
export const FIND_DELAY_MS = 120;
export const MAX_QUERY_CHARS = 200;

/** A jump to the item holding the active match: what hides it opens, and it comes into view. */
export interface FindReveal {
  itemId: string;
  /** New for every jump, so the same item opens again after the person closed it. */
  serial: number;
}

/**
 * What lies before the part that is searched: nothing, more to load, a part that could not be
 * loaded, or one the view has no room for.
 */
export type FindEarlier = 'none' | 'more' | 'away' | 'cut';

export interface ChatFind {
  /** What is looked for, once typing paused. */
  query: string;
  /** What `matches` were found for: the old query's stay until the new one's are in. */
  foundQuery: string | null;
  matches: readonly FindMatch[];
  /** More were there than `matches` keeps. */
  isCapped: boolean;
  /** Which of `matches` is the current one; -1 while there is none. */
  active: number;
  revealed: FindReveal | null;
  earlier: FindEarlier;
  /**
   * What is looked for is looked for further back too: until a match older than all that was there
   * when that began comes in, or the person stops it. One that comes in below ends nothing.
   */
  isLooking: boolean;
}

interface FindStore {
  finds: Record<string, ChatFind>;
}

const NEW_FIND: ChatFind = {
  query: '',
  foundQuery: null,
  matches: [],
  isCapped: false,
  active: -1,
  revealed: null,
  earlier: 'none',
  isLooking: false,
};

export const useFindStore = create<FindStore>()(() => ({ finds: {} }));

let serial = 0;

function update(tabId: string, change: (find: ChatFind) => ChatFind): void {
  useFindStore.setState((state) => {
    const find = state.finds[tabId];
    if (!find) return state;
    const next = change(find);
    return next === find ? state : { finds: { ...state.finds, [tabId]: next } };
  });
}

function revealOf(matches: readonly FindMatch[], active: number): FindReveal | null {
  const match = matches[active];
  serial += 1;
  return match ? { itemId: match.itemId, serial } : null;
}

export function useChatFind(tabId: string): ChatFind | null {
  return useFindStore((state) => state.finds[tabId] ?? null);
}

export function openChatFind(tabId: string): void {
  useFindStore.setState((state) =>
    state.finds[tabId] ? state : { finds: { ...state.finds, [tabId]: NEW_FIND } },
  );
}

export function closeChatFind(tabId: string): void {
  useFindStore.setState((state) => {
    if (!state.finds[tabId]) return state;
    const { [tabId]: _closed, ...finds } = state.finds;
    return { finds };
  });
}

/** A new thing to look for. */
export function searchChat(tabId: string, query: string): void {
  const next = query.slice(0, MAX_QUERY_CHARS);
  update(tabId, (find) => (find.query === next ? find : { ...find, query: next, isLooking: true }));
}

/** What was looked for is not in the part that is loaded: page by page, more of it is. */
export function isLookingBack(find: ChatFind): boolean {
  // Until the loaded part was looked through for a new query, what the old one found stands.
  const isKnown = find.foundQuery === find.query || find.matches.length === 0;
  return (
    find.earlier === 'more' &&
    find.isLooking &&
    isKnown &&
    find.query.trim() !== '' &&
    !find.isCapped
  );
}

/** Goes on back to the next match before those there are. */
export function lookBack(tabId: string): void {
  update(tabId, (find) => ({ ...find, isLooking: true }));
}

export function stopLookingBack(tabId: string): void {
  update(tabId, (find) => ({ ...find, isLooking: false }));
}

/** The transcript says what lies before what it holds. */
export function noteEarlier(tabId: string, earlier: FindEarlier): void {
  update(tabId, (find) => (find.earlier === earlier ? find : { ...find, earlier }));
}

/**
 * What the drawn conversation holds for `query`. `active` is the match to make current; with
 * `isJump` the transcript also brings it into view, as it is what was looked for.
 */
export function showMatches(
  tabId: string,
  query: string,
  found: { matches: readonly FindMatch[]; isCapped: boolean },
  active: number,
  isJump: boolean,
): void {
  update(tabId, (find) => {
    if (find.query !== query) return find;
    const index =
      found.matches.length === 0 ? -1 : Math.min(Math.max(active, 0), found.matches.length - 1);
    return {
      ...find,
      foundQuery: query,
      matches: found.matches,
      isCapped: found.isCapped,
      active: index,
      revealed: isJump && index >= 0 ? revealOf(found.matches, index) : find.revealed,
      isLooking: find.isLooking && !(isJump && index >= 0),
    };
  });
}

/** The next match (`1`) or the previous one (`-1`), wrapping at either end. */
export function stepChatFind(tabId: string, by: 1 | -1): void {
  update(tabId, (find) => {
    const count = find.matches.length;
    if (count === 0 || find.foundQuery !== find.query) return find;
    const from = find.active < 0 ? (by > 0 ? -1 : 0) : find.active;
    const active = (from + by + count) % count;
    return { ...find, active, revealed: revealOf(find.matches, active) };
  });
}
