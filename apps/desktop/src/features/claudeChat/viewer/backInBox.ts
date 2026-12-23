// What comes back to the box: a message that did not go, or one taken out of the queue. A picture
// that finds no room there, or could not be had again, is said.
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

/** Puts a message back ahead of what was typed and added since it left the box. */
export function putBack(tabId: string, draft: ComposerDraft): void {
  sayImagesLost(restoreDraft(tabId, draft));
}
