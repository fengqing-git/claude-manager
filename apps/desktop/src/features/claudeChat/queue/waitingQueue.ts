// Messages written while Claude is busy. The CLI's own queue is in its terminal and can only be
// typed into, so the view keeps its own list and hands it over when the turn ends, as the CLI
// does with what is typed while it works: texts in a row go as one prompt, a message with photos
// goes alone. Each goes into the terminal's box, as every message does.
import { stopTurn } from '../bridgeSession';
import { isBusy, type QueuedPrompt } from '../chatModel';
import { useChatStore } from '../chatStore';
import { MAX_IMAGES, MAX_PROMPT_CHARS, type PendingImage } from '../composerFiles';
import { addDraftImages, readDraft, restoreWaiting, setDraftText } from '../draft/draftStore';
import { releaseImage } from '../kit/imageBlobs';
import * as daemon from '../viewer/daemonChat';
import { isDaemonTab } from '../viewer/engineSwitch';

export const MAX_WAITING = 20;

/** Tabs whose head is being handed over right now (photos take a while). */
const delivering = new Set<string>();

const store = () => useChatStore.getState();
const waitingOf = (tabId: string) => store().chats[tabId]?.waiting ?? [];

/**
 * What goes next: the first entry and the text-only entries right after it, as one prompt whose
 * texts are joined by a blank line; or a photo entry alone. Null when nothing waits.
 */
export function nextBatch(
  waiting: readonly QueuedPrompt[],
): { ids: readonly string[]; text: string; images: readonly PendingImage[] } | null {
  const [head, ...rest] = waiting;
  if (!head) return null;
  if (head.images.length > 0) return { ids: [head.id], text: head.text, images: head.images };
  const ids = [head.id];
  let text = head.text;
  for (const entry of rest) {
    const joined = `${text}\n\n${entry.text}`;
    if (entry.images.length > 0 || joined.length > MAX_PROMPT_CHARS) break;
    ids.push(entry.id);
    text = joined;
  }
  return { ids, text, images: [] };
}

/** Puts a message at the end of the list; false when the list is full. */
export function enqueue(tabId: string, text: string, images: readonly PendingImage[]): boolean {
  if (!store().chats[tabId] || waitingOf(tabId).length >= MAX_WAITING) return false;
  const entry: QueuedPrompt = { id: crypto.randomUUID(), text, images, state: 'waiting' };
  store().updateWaiting(tabId, (waiting) => [...waiting, entry]);
  return true;
}

function joinAhead(first: string, second: string): string {
  return [first, second].filter((part) => part !== '').join('\n');
}

/**
 * Moves one entry back into the box: its text ahead of what is typed, its photos after the box's.
 * False, and nothing moves, when the box has no room for its photos.
 */
export function takeBack(tabId: string, entryId: string): boolean {
  if (isDaemonTab(tabId)) return daemon.takeBack(tabId, entryId);
  const entry = waitingOf(tabId).find((item) => item.id === entryId);
  if (!entry) return true;
  const draft = readDraft(tabId);
  if (draft.images.length + entry.images.length > MAX_IMAGES) return false;
  store().updateWaiting(tabId, (waiting) => waiting.filter((item) => item.id !== entryId));
  setDraftText(tabId, joinAhead(entry.text, draft.text));
  addDraftImages(tabId, entry.images);
  return true;
}

/** Drops one entry without sending it or putting it back; its photos are let go. */
export function discard(tabId: string, entryId: string): void {
  if (isDaemonTab(tabId)) {
    daemon.discard(tabId, entryId);
    return;
  }
  const entry = waitingOf(tabId).find((item) => item.id === entryId);
  if (!entry) return;
  store().updateWaiting(tabId, (waiting) => waiting.filter((item) => item.id !== entryId));
  for (const image of entry.images) releaseImage(image.preview);
}

/**
 * Moves the whole list back into the box in order, as the CLI's `↑` does, stopping before the
 * first entry whose photos no longer fit. Returns how many entries moved.
 */
export function takeBackAll(tabId: string): number {
  if (isDaemonTab(tabId)) return daemon.takeBackAll(tabId);
  const draft = readDraft(tabId);
  let room = MAX_IMAGES - draft.images.length;
  const taken: QueuedPrompt[] = [];
  for (const entry of waitingOf(tabId)) {
    if (entry.images.length > room) break;
    room -= entry.images.length;
    taken.push(entry);
  }
  if (taken.length === 0) return 0;
  const ids = new Set(taken.map((entry) => entry.id));
  store().updateWaiting(tabId, (waiting) => waiting.filter((entry) => !ids.has(entry.id)));
  const texts = taken.map((entry) => entry.text).filter((text) => text !== '');
  setDraftText(tabId, joinAhead(texts.join('\n'), draft.text));
  addDraftImages(
    tabId,
    taken.flatMap((entry) => entry.images),
  );
  return taken.length;
}

/**
 * Sends what waits without waiting for the turn: a running turn is stopped, and its end hands the
 * list over. With no turn running, the head goes now, also after it failed.
 */
export function sendNow(tabId: string): void {
  if (isDaemonTab(tabId)) {
    daemon.sendNow(tabId);
    return;
  }
  const chat = store().chats[tabId];
  if (chat?.phase !== 'active') return;
  if (chat.isRunning) {
    stopTurn(tabId);
    return;
  }
  if (chat.awaitingTurn) return;
  store().updateWaiting(tabId, (waiting) => {
    const [head, ...rest] = waiting;
    return head?.state === 'failed' ? [{ ...head, state: 'waiting' }, ...rest] : waiting;
  });
  void deliverWaiting(tabId);
}

/**
 * Hands the head of the list to the CLI once the tab is not busy. A batch the terminal's box
 * cannot take goes back first, its head marked failed, and stops the list until it is sent again.
 */
export async function deliverWaiting(tabId: string): Promise<void> {
  // The daemon's queue goes by itself when the turn ends.
  if (isDaemonTab(tabId)) return;
  const chat = store().chats[tabId];
  if (chat?.phase !== 'active' || isBusy(chat) || delivering.has(tabId)) return;
  const [head] = chat.waiting;
  if (!head || head.state === 'failed') return;
  const batch = nextBatch(chat.waiting);
  if (!batch) return;
  const ids = new Set(batch.ids);
  const taken = chat.waiting.filter((entry) => ids.has(entry.id));
  store().updateWaiting(tabId, (waiting) => waiting.filter((entry) => !ids.has(entry.id)));
  delivering.add(tabId);
  // Busy while it goes in, so nothing else is sent past it; the row the CLI reports for it shows
  // that it waited.
  store().handOverQueued(tabId);
  try {
    // Imported late: `composerSend` queues through this module.
    const { sendMessage } = await import('../composerSend');
    const isSent = await sendMessage(tabId, batch.text, batch.images);
    if (isSent) return;
    const now = store().chats[tabId];
    if (!now) {
      for (const entry of taken) for (const image of entry.images) releaseImage(image.preview);
    } else if (now.phase !== 'active') {
      restoreWaiting(tabId, taken);
    } else {
      store().setAwaitingTurn(tabId, false);
      const [first = head, ...rest] = taken;
      store().updateWaiting(tabId, (waiting) => [
        { ...first, state: 'failed' },
        ...rest,
        ...waiting,
      ]);
    }
  } finally {
    delivering.delete(tabId);
  }
}
