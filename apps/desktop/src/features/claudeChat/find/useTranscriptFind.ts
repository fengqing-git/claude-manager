// The drawn conversation's side of find: it looks through the items its rows draw and says what it
// found, following the conversation as it grows.
import { type RefObject, useEffect, useMemo, useRef, useState } from 'react';
import type { ChatItem } from '../chatModel';
import { drawnItems, type Row } from '../transcript/rows';
import { type FindMatch, findMatches, findTargets } from './findModel';
import {
  type ChatFind,
  FIND_DELAY_MS,
  type FindEarlier,
  noteEarlier,
  showMatches,
  useChatFind,
  useFindStore,
} from './findStore';

const NOTHING = { matches: [] as readonly FindMatch[], isCapped: false };
const NO_ITEMS: readonly ChatItem[] = [];

/** What came before the rows, and the transcript's way to it. */
export interface EarlierRows {
  state: FindEarlier;
  /** A page of them is on its way. */
  isLoading: boolean;
  load: () => void;
}

/** The place in the conversation of the first item at least partly on screen. */
function firstShown(scroller: HTMLElement | null, order: ReadonlyMap<string, number>): number {
  // Nothing laid out (a view not on screen yet): the conversation starts at its top.
  if (!scroller || scroller.clientHeight === 0) return 0;
  const top = scroller.getBoundingClientRect().top;
  for (const element of scroller.querySelectorAll('[data-item-id]')) {
    if (element.getBoundingClientRect().bottom <= top) continue;
    const id = (element.getAttribute('data-item-id') ?? '').split(' ')[0] ?? '';
    const at = order.get(id);
    if (at !== undefined) return at;
  }
  return Number.POSITIVE_INFINITY;
}

/** A new query starts at the first match from the first row on screen, else at the last one. */
export function firstActive(
  matches: readonly FindMatch[],
  order: ReadonlyMap<string, number>,
  from: number,
): number {
  const index = matches.findIndex((match) => (order.get(match.itemId) ?? -1) >= from);
  return index >= 0 ? index : matches.length - 1;
}

/** As the conversation grows, the current match stays the current one. */
export function keptActive(find: ChatFind, matches: readonly FindMatch[]): number {
  const current = find.matches[find.active];
  if (!current) return find.active;
  const index = matches.findIndex(
    (match) => match.itemId === current.itemId && match.index === current.index,
  );
  return index >= 0 ? index : find.active;
}

/** Looking further back, the nearest one older than the item at `from`; -1 while there is none. */
export function olderActive(
  matches: readonly FindMatch[],
  order: ReadonlyMap<string, number>,
  from: number,
): number {
  return matches.findLastIndex((match) => (order.get(match.itemId) ?? from) < from);
}

/**
 * Looks through what `rows` draw for the open find of `tabId`: at once for a new query and for a
 * page of `earlier` ones, and at most every FIND_DELAY_MS while the conversation streams. With
 * nothing there it loads page after page of `earlier`, until something is or the person stops it.
 */
export function useTranscriptFind(
  tabId: string,
  rows: readonly Row[],
  scroller: RefObject<HTMLElement | null>,
  earlier: EarlierRows,
): ChatFind | null {
  const find = useChatFind(tabId);
  const isOpen = find !== null;
  const query = find?.query ?? '';
  // Worked out only while the bar is open: a closed find costs the streaming conversation nothing.
  const items = useMemo(() => (isOpen ? drawnItems(rows) : NO_ITEMS), [isOpen, rows]);
  const [searched, setSearched] = useState(items);
  const [searchedFor, setSearchedFor] = useState(query);
  const isPageIn = isOpen && searched !== items && searched[0] !== items[0];
  if (searchedFor !== query || isPageIn) {
    setSearchedFor(query);
    setSearched(items);
  }
  const latest = useRef(items);
  latest.current = items;
  const isBehind = isOpen && searched !== items;
  useEffect(() => {
    if (!isBehind) return;
    const timer = window.setTimeout(() => setSearched(latest.current), FIND_DELAY_MS);
    return () => window.clearTimeout(timer);
  }, [isBehind]);

  const found = useMemo(
    () => (isOpen && query.trim() !== '' ? findMatches(findTargets(searched), query) : NOTHING),
    [isOpen, searched, query],
  );
  const order = useMemo(() => new Map(searched.map((item, at) => [item.id, at])), [searched]);

  const { state, isLoading } = earlier;
  useEffect(() => {
    if (isOpen) noteEarlier(tabId, state);
  }, [isOpen, tabId, state]);

  const isLooking = find?.isLooking === true;
  const shownFor = useRef<string | null>(null);
  /** The items there were as it began to look back: only what is older than those is gone to. */
  const known = useRef<ReadonlyMap<string, number> | null>(null);
  useEffect(() => {
    if (!isOpen) {
      shownFor.current = null;
      known.current = null;
      return;
    }
    const current = useFindStore.getState().finds[tabId];
    if (!current || current.query !== query) return;
    const isNew = shownFor.current !== query;
    shownFor.current = query;
    if (isNew || !isLooking) known.current = null;
    known.current ??= isLooking ? order : null;
    const from = searched.findIndex((item) => known.current?.has(item.id));
    const older = olderActive(found.matches, order, from);
    const isFresh = isNew || current.foundQuery !== query || current.active < 0;
    const active =
      older >= 0
        ? older
        : isFresh
          ? firstActive(found.matches, order, firstShown(scroller.current, order))
          : keptActive(current, found.matches);
    showMatches(tabId, query, found, active, isNew || older >= 0);
  }, [isOpen, tabId, query, searched, found, order, isLooking, scroller]);

  const load = useRef(earlier.load);
  load.current = earlier.load;
  // Only once it is known that nothing in the pages that came is it.
  const isMissing =
    isLooking && query.trim() !== '' && !found.isCapped && find?.matches === found.matches;
  const isWanted = isOpen && isMissing && !isBehind && state === 'more' && !isLoading;
  // biome-ignore lint/correctness/useExhaustiveDependencies: a page with none of it calls for the next.
  useEffect(() => {
    if (isWanted) load.current();
  }, [isWanted, query, searched]);

  return find;
}
