// What waited on the app's own engine, handed to the daemon's queue when a tab goes on there
// (`stage2.md`, 第 1 階段的 record): a version 1 record's waiting messages, in order and once,
// their pictures read back from the host that kept them; else what this window still held.
import type { QueuedPrompt } from '../chatModel';
import type { PendingImage } from '../composerFiles';
import { release } from '../draft/draftStore';
import type { WaitingRecord } from '../hosting/chatRecord';
import { fetchImage, type ImageClient } from '../hosting/hostImages';
import { handMessage } from './daemonSend';
import { takeWaitingPutBack } from './waitingPutBack';

async function picturesOf(
  client: ImageClient,
  host: string,
  entry: WaitingRecord,
): Promise<PendingImage[] | null> {
  const fetched = await Promise.all(entry.images.map((image) => fetchImage(client, host, image)));
  const images = fetched.filter((image): image is PendingImage => image !== null);
  return images.length === entry.images.length && entry.isMissingImages !== true ? images : null;
}

/**
 * What waited, handed to the daemon's queue in order: the record's (pictures read back from the
 * host it was kept on), else what this window still held. A message whose pictures are not all
 * there goes back in the box instead, for the person to look at; so does one the daemon refused.
 */
export async function handOverWaiting(
  tabId: string,
  from: { client: ImageClient; host: string; waiting: readonly WaitingRecord[] } | null,
  held: readonly QueuedPrompt[],
  putInBox: (waiting: readonly QueuedPrompt[]) => void,
): Promise<void> {
  const wasPutBack = takeWaitingPutBack(tabId);
  const isRecorded = from !== null && from.waiting.length > 0 && !wasPutBack;
  const left: QueuedPrompt[] = [];
  if (isRecorded) {
    for (const entry of from.waiting) {
      const images = await picturesOf(from.client, from.host, entry);
      const handed = images === null ? 'kept' : await handMessage(tabId, entry.text, images);
      if (handed === 'queued' || handed === 'sent') release(images ?? []);
      else left.push({ id: entry.id, text: entry.text, images: images ?? [], state: 'failed' });
    }
  } else {
    for (const entry of held) {
      const handed = await handMessage(tabId, entry.text, entry.images);
      if (handed === 'queued' || handed === 'sent') release(entry.images);
      else left.push(entry);
    }
  }
  if (left.length > 0) putInBox(left);
}
