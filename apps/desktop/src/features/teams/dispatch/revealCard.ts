// Bringing a suggestion card into view from elsewhere on the page: a task waiting on it says
// 「等你處理建議卡」, and the conversation that holds the card scrolls to it and puts the focus on
// its heading once it shows.

/** A request nobody takes in this long lapses, so a card shown later never jumps into view. */
const PENDING_MS = 4000;

/**
 * Longer than a sheet takes to slide away and give the focus back, and than the conversation
 * takes to settle at its end once read: the card is brought into view after both.
 */
const SETTLE_MS = 450;

let pending: { card: string; at: number } | null = null;
const shown = new Map<string, () => void>();

/** Once the page settles, by whichever copy of the card shows then: it may have been drawn anew. */
function revealLater(id: string): void {
  window.setTimeout(() => shown.get(id)?.(), SETTLE_MS);
}

/** Brings card `id` into view now if it shows, else as soon as it mounts. */
export function revealCard(id: string): void {
  if (shown.has(id)) {
    pending = null;
    revealLater(id);
    return;
  }
  pending = { card: id, at: Date.now() };
}

/**
 * Card `id` is on the page: it answers a reveal from now on, and one asked for just before it
 * mounted. The returned function forgets it.
 */
export function cardShown(id: string, reveal: () => void): () => void {
  shown.set(id, reveal);
  if (pending?.card === id && Date.now() - pending.at <= PENDING_MS) {
    pending = null;
    revealLater(id);
  }
  return () => {
    if (shown.get(id) === reveal) shown.delete(id);
  };
}
