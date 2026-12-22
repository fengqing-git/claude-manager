// The timeline a viewer holds: items in their order, each with the `seq` its content is as of,
// within the bounds the daemon keeps (`items.rs`): the newest `KEPT_ITEMS`, and cards still
// waiting beyond them.
import type { ChatItem } from '@/gen/proto';
import { promptTitle } from '../promptTitle';
import { KEPT_ITEMS, MAX_EXTRA_CARDS } from './limits';

export interface ViewerEntry {
  readonly item: ChatItem;
  /** The `seq` its content is as of: a streamed piece applies only past it. */
  readonly asOf: number;
  /** When a call settled, or a thinking block last grew, as the events said. */
  readonly endedAt: number | null;
  /**
   * Where it shows: its `order` as the snapshot or the events gave it, kept while it is held.
   * An older page goes before all held whatever its orders say: the record's are not memory's.
   */
  readonly place: number;
}

/** What a conversation's first messages name it: as `chatModel` takes it from each `user`. */
export interface SaidTitle {
  readonly title: string | null;
  readonly isPasted: boolean;
}

export const NO_TITLE: SaidTitle = { title: null, isPasted: false };

/** Rows that say where a conversation runs or what became of it: alone, they are none of it. */
const ASIDES: readonly ChatItem['body']['kind'][] = ['worktree', 'notice'];

/** Whether an item is part of what was said and done. */
export function isTalk(item: ChatItem): boolean {
  return !ASIDES.includes(item.body.kind);
}

export function isWaitingCard(item: ChatItem): boolean {
  return item.body.kind === 'card' && item.body.state.state === 'pending';
}

function isBefore(a: ChatItem, b: ChatItem): boolean {
  return a.order < b.order || (a.order === b.order && a.id < b.id);
}

function isPlacedBefore(a: ViewerEntry, b: ViewerEntry): boolean {
  return a.place < b.place || (a.place === b.place && a.item.id < b.item.id);
}

export function indexOfItem(entries: readonly ViewerEntry[], id: string): number {
  for (let index = entries.length - 1; index >= 0; index -= 1) {
    if (entries[index]?.item.id === id) return index;
  }
  return -1;
}

/** `entry` in its place, in for the one of its id if there was one. */
export function putEntry(entries: readonly ViewerEntry[], entry: ViewerEntry): ViewerEntry[] {
  const was = indexOfItem(entries, entry.item.id);
  const kept = was < 0 ? [...entries] : [...entries.slice(0, was), ...entries.slice(was + 1)];
  let at = kept.length;
  while (at > 0 && isPlacedBefore(entry, kept[at - 1] as ViewerEntry)) at -= 1;
  kept.splice(at, 0, entry);
  return kept;
}

/**
 * Within the bounds: the oldest go first, a waiting card only once the cards alone are over.
 * `isDropped` says whether anything went.
 */
export function trimEntries(entries: ViewerEntry[]): {
  entries: ViewerEntry[];
  isDropped: boolean;
} {
  if (entries.length <= KEPT_ITEMS) return { entries, isDropped: false };
  const over = entries.length - KEPT_ITEMS;
  const isCardsOver = entries.length > KEPT_ITEMS + MAX_EXTRA_CARDS;
  let dropping = over;
  const kept = entries.filter((entry) => {
    if (dropping === 0) return true;
    if (!isCardsOver && isWaitingCard(entry.item)) return true;
    dropping -= 1;
    return false;
  });
  return { entries: kept, isDropped: kept.length < entries.length };
}

/** Items in their order, one per id: of two with the same id, the later one stands. */
export function entriesOf(
  items: readonly ChatItem[],
  entryOf: (item: ChatItem) => ViewerEntry,
): ViewerEntry[] {
  let entries: ViewerEntry[] = [];
  for (const item of items) entries = putEntry(entries, entryOf(item));
  return entries;
}

/**
 * An older page joined in before what is held, in its own order: below the first held, and
 * below where memory's own items go (their orders start at 0), as the record's items come with
 * orders of their own. Items held already keep their newer content and their place.
 */
export function joinOlder(
  entries: readonly ViewerEntry[],
  page: readonly ChatItem[],
  asOf: number,
): { entries: ViewerEntry[]; isCut: boolean } {
  const held = new Set(entries.map((entry) => entry.item.id));
  // Of two with the same id, the later one stands.
  const byId = new Map<string, ChatItem>();
  for (const item of page) if (!held.has(item.id)) byId.set(item.id, item);
  const fresh = [...byId.values()].sort((a, b) => (isBefore(a, b) ? -1 : isBefore(b, a) ? 1 : 0));
  const floor = Math.min(0, ...entries.map((entry) => entry.place));
  const older = fresh.map((item, at) => ({
    item,
    asOf,
    endedAt: null,
    place: floor - fresh.length + at,
  }));
  const joined = [...older, ...entries];
  // Older items that do not fit are the page's oldest, which a cursor can no longer reach.
  const room = Math.max(KEPT_ITEMS, entries.length);
  if (joined.length <= room) return { entries: joined, isCut: false };
  return { entries: joined.slice(joined.length - room), isCut: true };
}

/** A message heard: until one has words to name the conversation by, each one is looked at. */
export function hearMessage(said: SaidTitle, text: string): SaidTitle {
  if (said.title !== null) return said;
  const named = promptTitle(text);
  if (named.title === null && !named.isPasteOnly) return said;
  return { title: named.title, isPasted: said.isPasted || named.isPasteOnly };
}

/** The title the messages among `items` give, in their order. */
export function titleOf(items: readonly ChatItem[], from: SaidTitle = NO_TITLE): SaidTitle {
  let said = from;
  for (const item of items) {
    if (item.body.kind === 'user') said = hearMessage(said, item.body.text);
    if (said.title !== null) break;
  }
  return said;
}

/** The first message among `items` with words to name the conversation by. */
export function firstTitle(items: readonly ChatItem[]): string | null {
  for (const item of items) {
    if (item.body.kind !== 'user') continue;
    const { title } = promptTitle(item.body.text);
    if (title) return title;
  }
  return null;
}
