// What comes back to the box: a message that did not go, or one taken out of the queue. A picture
// that finds no room there, or could not be had again, is said, and so is a text's lost end.
import { i18n } from '@/i18n';
import { showToast } from '@/ui/Toast';
import { type ComposerDraft, restoreDraft } from '../draft/draftStore';

/** Pictures of a message that came back without them: nothing else holds them any more. */
export function sayImagesLost(count: number): void {
  if (count === 0) return;
  showToast({
    title: i18n.t('chat.queue.imagesLost', { count }),
    tone: 'warn',
    leavesBoxFree: true,
  });
}

/** A message that came back as its start alone: nothing else holds the rest any more. */
export function sayEndLost(): void {
  showToast({ title: i18n.t('chat.queue.endLost'), tone: 'warn', leavesBoxFree: true });
}

/** Puts a message back ahead of what was typed and added since it left the box. */
export function putBack(tabId: string, draft: ComposerDraft): void {
  sayImagesLost(restoreDraft(tabId, draft));
}
