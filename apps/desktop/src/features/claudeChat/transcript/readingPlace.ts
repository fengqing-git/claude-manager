// Where the person was reading in each tab's conversation when it left the screen, for another tab
// or the terminal: it opens there again. One left at its end keeps no place, and opens at its end.
import { useChatStore } from '../chatStore';
import { type Row, rowIndexOf } from './rows';

export interface ReadingPlace {
  /** The first item on screen, and how far below the top of the view it started. */
  item: string;
  offset: number;
  /** How many rows were drawn. */
  rowLimit: number;
  /** The last row the person had seen at the end, before they read further up. */
  seen: string | null;
  /** The cards they answered in this window since the conversation opened: no news to them. */
  answered: ReadonlySet<string>;
}

/** With the session it was in: `/clear` goes on in the same tab, and its items count anew. */
const places = new Map<string, ReadingPlace & { session: string | null }>();

useChatStore.subscribe((state, before) => {
  if (state.chats === before.chats) return;
  for (const tabId of places.keys()) if (!state.chats[tabId]) places.delete(tabId);
});

/** Keeps where the tab was read, or that it was at its end (null); nothing for a closed tab. */
export function keepPlace(tabId: string, place: ReadingPlace | null): void {
  const chat = useChatStore.getState().chats[tabId];
  if (chat && place) places.set(tabId, { ...place, session: chat.sessionId });
  else places.delete(tabId);
}

/** Where to open the tab again, drawing enough rows for it; null for its end. */
export function keptPlace(tabId: string, rows: readonly Row[]): ReadingPlace | null {
  const place = places.get(tabId);
  if (!place || place.session !== useChatStore.getState().chats[tabId]?.sessionId) return null;
  const index = rowIndexOf(rows).get(place.item);
  if (index === undefined) return null;
  const { session: _, ...kept } = place;
  return { ...kept, rowLimit: Math.max(place.rowLimit, rows.length - index) };
}

/** The first item of `log` at least partly on screen in `view`. */
export function firstShown(
  view: Element,
  log: Element,
): Pick<ReadingPlace, 'item' | 'offset'> | null {
  const { top } = view.getBoundingClientRect();
  for (const element of log.querySelectorAll('[data-item-id]')) {
    const box = element.getBoundingClientRect();
    const item = element.getAttribute('data-item-id')?.split(' ')[0];
    if (item && box.bottom > top) return { item, offset: box.top - top };
  }
  return null;
}
