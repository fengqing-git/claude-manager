// Tabs whose box held pictures or files as the app closed: the record keeps only its words, so
// the conversation says once, when it shows, that they have to be added again.
import { useChatStore } from '../chatStore';

/** The `detail` of the `file_failed` notice that says so. */
export const NOT_KEPT = 'notKept';

/** What ends each tab's wait for its conversation to show. */
const unsaid = new Map<string, () => void>();

export function forgetAttachmentsNotKept(tabId: string): void {
  unsaid.get(tabId)?.();
  unsaid.delete(tabId);
}

export function noteAttachmentsNotKept(tabId: string): void {
  forgetAttachmentsNotKept(tabId);
  const stop = useChatStore.subscribe((state) => {
    if (state.chats[tabId]?.phase !== 'active') return;
    forgetAttachmentsNotKept(tabId);
    state.notify(tabId, 'file_failed', NOT_KEPT);
  });
  unsaid.set(tabId, stop);
}
