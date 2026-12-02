import { useChatStore } from '@/features/claudeChat/chatStore';
import { millis } from '@/features/claudeChat/viewer/decode';
import type { ViewerEntry } from '@/features/claudeChat/viewer/viewerItems';

const NO_TIMES: ReadonlyMap<string, number> = new Map();
const read = new WeakMap<readonly ViewerEntry[], ReadonlyMap<string, number>>();

/** When each item of a conversation came, read once per version of its entries. */
export function timesOf(entries: readonly ViewerEntry[] | undefined): ReadonlyMap<string, number> {
  if (!entries) return NO_TIMES;
  const known = read.get(entries);
  if (known) return known;
  const at = new Map<string, number>();
  for (const entry of entries) {
    const ms = millis(entry.item.at);
    if (ms !== null) at.set(entry.item.id, ms);
  }
  read.set(entries, at);
  return at;
}

/**
 * When one item came. A row reads its own time, so a row whose time came later is drawn again
 * alone, and the rows around it stay as they were.
 */
export function useItemTime(chatKey: string, item: string): number | null {
  return useChatStore((state) => timesOf(state.viewers[chatKey]?.viewer.entries).get(item) ?? null);
}
