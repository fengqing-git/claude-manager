import type { ChatRef } from '@/ipc/types';

type Go = (chat: ChatRef) => void;

const listeners = new Set<Go>();

/**
 * Goes to a conversation in its account, the way a card of the notice window leads there: its
 * tab comes on screen, else it is taken up from its row in that account's list.
 */
export function goToChat(chat: ChatRef): void {
  for (const go of listeners) go(chat);
}

export function onGoToChat(go: Go): () => void {
  listeners.add(go);
  return () => {
    listeners.delete(go);
  };
}
