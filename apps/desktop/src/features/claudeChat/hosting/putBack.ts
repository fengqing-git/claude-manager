// What a held tab's record kept, put back for a later launch of the app: the draft's words,
// the messages that waited with their pictures, and what waited to go in on another's behalf.
import type { QueuedPrompt } from '../chatModel';
import type { PendingImage } from '../composerFiles';
import { readDraft, restoreWaiting, setDraftText } from '../draft/draftStore';
import { post } from '../subSession/courier';
import { noteWaitingPutBack } from '../viewer/waitingPutBack';
import type { ParcelRecord, WaitingRecord } from './chatRecord';
import { fetchImage, type ImageClient, noteKept } from './hostImages';

/** A picture the host does not hand back by then is taken as lost. */
const IMAGE_WAIT_MS = 15_000;

/** Each tab's waiting messages still coming back from its host. */
const fetching = new Map<string, Promise<void>>();

function withDeadline<T>(promise: Promise<T>, fallback: T): Promise<T> {
  return new Promise((resolve) => {
    const timer = window.setTimeout(() => resolve(fallback), IMAGE_WAIT_MS);
    void promise.then((value) => {
      window.clearTimeout(timer);
      resolve(value);
    });
  });
}

/**
 * The record's waiting messages with their pictures fetched from the host. One whose pictures
 * are not all there comes back stopped (`failed`), for the person to look at before it goes.
 * With `isKept`, the pictures stay on the host for as long as the messages wait.
 */
export function waitingFromRecord(
  tabId: string,
  host: string,
  client: ImageClient,
  entries: readonly WaitingRecord[],
  isKept: boolean,
): Promise<QueuedPrompt[]> {
  const fetched = fetchWaiting(tabId, host, client, entries, isKept);
  const settled = fetched.then(() => {
    if (fetching.get(tabId) === settled) fetching.delete(tabId);
  });
  fetching.set(tabId, settled);
  return fetched;
}

/** Settles once the tab's waiting messages are all back from its host. */
export function putBackSettled(tabId: string): Promise<void> {
  return fetching.get(tabId) ?? Promise.resolve();
}

function fetchWaiting(
  tabId: string,
  host: string,
  client: ImageClient,
  entries: readonly WaitingRecord[],
  isKept: boolean,
): Promise<QueuedPrompt[]> {
  return Promise.all(
    entries.map(async (entry): Promise<QueuedPrompt> => {
      const fetched = await Promise.all(
        entry.images.map(async (image) => {
          const pending = await withDeadline(fetchImage(client, host, image), null);
          if (pending && isKept) noteKept(tabId, host, pending.id, image);
          return pending;
        }),
      );
      const images = fetched.filter((image): image is PendingImage => image !== null);
      const isWhole = images.length === entry.images.length && entry.isMissingImages !== true;
      return { id: entry.id, text: entry.text, images, state: isWhole ? entry.state : 'failed' };
    }),
  );
}

/** The draft's words, unless something is written in the box already. */
export function putBackDraft(tabId: string, text: string): void {
  if (text !== '' && readDraft(tabId).text === '') setDraftText(tabId, text);
}

/** Messages that can no longer wait go back in the box, ahead of what it holds. */
export function putBackInBox(tabId: string, waiting: readonly QueuedPrompt[]): void {
  noteWaitingPutBack(tabId);
  restoreWaiting(tabId, waiting);
}

export function putBackOutbox(tabId: string, parcels: readonly ParcelRecord[]): void {
  for (const parcel of parcels) post(tabId, parcel);
}
