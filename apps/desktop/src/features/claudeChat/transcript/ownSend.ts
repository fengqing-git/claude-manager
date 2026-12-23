// Hears that what this window's box held went, sent or queued, and that a card was answered in this
// window. A message or an answer from a phone, or a notice, goes another way and is not heard here.
import { useChatStore } from '../chatStore';
import { onRecordChange } from '../hosting/recordSignals';

/** Calls `onSent` for each message of the tab's own box, once it went; returns how to stop. */
export function onOwnSend(tabId: string, onSent: () => void): () => void {
  // A card answered here gives the same signal, in the very step that notes its answer.
  let isAnswer = false;
  const stopWatching = useChatStore.subscribe((state, before) => {
    if (state.viewers[tabId]?.answering === before.viewers[tabId]?.answering) return;
    isAnswer = true;
    queueMicrotask(() => {
      isAnswer = false;
    });
  });
  const stopListening = onRecordChange((id, isImmediate) => {
    if (id === tabId && isImmediate && !isAnswer) onSent();
  });
  return () => {
    stopWatching();
    stopListening();
  };
}

/** Calls `onAnswer` with the item of each card of the tab answered here; returns how to stop. */
export function onOwnAnswer(tabId: string, onAnswer: (itemId: string) => void): () => void {
  return useChatStore.subscribe((state, before) => {
    const answering = state.viewers[tabId]?.answering ?? {};
    const were = before.viewers[tabId]?.answering ?? {};
    if (answering === were) return;
    for (const id of Object.keys(answering)) if (!(id in were)) onAnswer(id);
  });
}
