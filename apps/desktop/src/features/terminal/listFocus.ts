/** Marks the conversation list, so what comes on screen can tell the keyboard is in it. */
export const CONVERSATION_LIST_ATTRIBUTE = 'data-conversation-list';

/** Marks a field of the list's own: the search, and a title being renamed. */
export const CONVERSATION_FIELD_ATTRIBUTE = 'data-conversation-field';

/** The person is typing in one of the list's fields. */
export function isInListField(): boolean {
  return document.activeElement?.hasAttribute(CONVERSATION_FIELD_ATTRIBUTE) === true;
}

/**
 * The keyboard is busy with the conversation list, moving through its rows or typing in one of
 * its fields: a conversation that comes on screen, or finishes loading, leaves the focus there,
 * so the next arrow or letter goes where the person means it. A click still hands it over.
 */
export function isBrowsingConversations(): boolean {
  if (isInListField()) return true;
  const active = document.activeElement;
  return (
    active instanceof HTMLElement &&
    active.matches('[data-focus-visible]') &&
    active.closest(`[${CONVERSATION_LIST_ATTRIBUTE}]`) !== null
  );
}
