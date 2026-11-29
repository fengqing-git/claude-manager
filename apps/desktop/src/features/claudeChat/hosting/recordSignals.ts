// Moments the chat part of a tab's record should be written: whatever changed it calls here, and
// the record's writer (recordSync.ts) listens. With no writer listening nothing happens, as before
// chat hosts.

type Listener = (tabId: string, isImmediate: boolean) => void;

const listeners = new Set<Listener>();

/**
 * Something the record keeps changed. `isImmediate` for what must survive a quit right after it:
 * a send, a message queued, a card answered; the rest is written once typing stops.
 */
export function noteRecordChange(tabId: string, isImmediate = false): void {
  for (const listener of listeners) listener(tabId, isImmediate);
}

export function onRecordChange(listener: Listener): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}
