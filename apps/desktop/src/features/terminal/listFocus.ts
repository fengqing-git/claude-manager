/** Marks the conversation list, so what comes on screen can tell the keyboard is in it. */
export const CONVERSATION_LIST_ATTRIBUTE = 'data-conversation-list';

/**
 * The keyboard is moving through the conversation list: each conversation it shows leaves the
 * focus there instead of taking it, so the arrows keep working. A click still hands it over.
 */
export function isBrowsingConversations(): boolean {
  const active = document.activeElement;
  return (
    active instanceof HTMLElement &&
    active.matches('[data-focus-visible]') &&
    active.closest(`[${CONVERSATION_LIST_ATTRIBUTE}]`) !== null
  );
}
