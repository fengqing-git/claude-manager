import type { DeskNotice, DeskNotices } from '@/ipc/types';

// A notice keeps its id for as long as it asks the same. Should another question come under that
// id all the same, what was picked or typed was for the one before: the next one gets a card of
// its own, and the old card is taken back like any other whose notice is over.

/** The card that stands for a notice, and what it asks there; null until it takes an answer. */
interface Ask {
  card: string;
  what: string | null;
}

/** By the daemon's ids. */
export type Asks = ReadonlyMap<string, Ask>;

/**
 * What an answer given here is for, and where it goes. What only tells something may go on to say
 * it in other words, and a notice that takes no answer now asks nothing else for that.
 */
function askOf({ group, answer, body }: DeskNotice): string | null {
  if (!answer) return null;
  if (group !== 'needsYou') return JSON.stringify([answer]);
  const what = body.kind === 'question' ? body.questions : 'text' in body ? body.text : null;
  return JSON.stringify([answer, what]);
}

/** Which card stands for `notice`. */
export function cardOf(asks: Asks, { id }: DeskNotice): string {
  return asks.get(id)?.card ?? id;
}

/** The cards for a new list; `held` are the notices whose cards are still here. */
export function asksOf(list: DeskNotices, before: Asks, held: readonly string[]): Asks {
  const asks = new Map([...before].filter(([id]) => held.includes(id)));
  for (const notice of list.notices) {
    const { id } = notice;
    const known = before.get(id);
    const what = askOf(notice) ?? known?.what ?? null;
    const isNext = known !== undefined && known.what !== null && known.what !== what;
    const card = isNext ? `${id}#${list.epoch}.${list.revision}` : cardOf(before, notice);
    asks.set(id, { card, what });
  }
  return asks;
}
