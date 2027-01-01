// What still waits in a conversation that cannot go on, for the box of the one started in its
// place: never sent there by itself, as it was said to a Claude that knew what came before.
import type { QueuedMessage } from '@/gen/proto';
import { withoutAttachmentNote } from '../attachmentNote';
import type { QueuedPrompt } from '../chatModel';
import { isOthersWords } from '../viewer/daemonQueue';
import { MAX_QUEUE_PREVIEW_CHARS } from '../viewer/limits';

/**
 * Whether this window holds all of it: a long message comes as its start only, and a picture as
 * its thumbnail. What a plugin or a sub-session says never becomes the person's to send.
 */
function isWhole({ text, images }: QueuedMessage): boolean {
  return images.length === 0 && [...text].length < MAX_QUEUE_PREVIEW_CHARS && !isOthersWords(text);
}

/** Every message that waits, for a box; null when one of them has to stay where it is. */
export function waitingWords(queue: readonly QueuedMessage[]): QueuedPrompt[] | null {
  if (!queue.every(isWhole)) return null;
  return queue.map(({ id, text }) => ({
    id,
    text: withoutAttachmentNote(text),
    images: [],
    state: 'waiting',
  }));
}
