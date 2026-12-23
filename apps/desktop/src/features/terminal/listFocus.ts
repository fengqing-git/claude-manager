/** Marks the conversation list, so what comes on screen can tell the keyboard is in it. */
export const CONVERSATION_LIST_ATTRIBUTE = 'data-conversation-list';

/** Marks a field of the list's own: the search, and a title being renamed. */
export const CONVERSATION_FIELD_ATTRIBUTE = 'data-conversation-field';

/** The list itself has the focus rather than one of its rows, as once the row that had it goes. */
export function isListFocused(): boolean {
  return document.activeElement?.hasAttribute(CONVERSATION_LIST_ATTRIBUTE) === true;
}

/** The person is typing in one of the list's fields. */
export function isInListField(): boolean {
  return document.activeElement?.hasAttribute(CONVERSATION_FIELD_ATTRIBUTE) === true;
}

/** The row of the list that has the focus, or had it last when it went. */
let row: Element | null = null;

export function noteListRow(element: Element | null): void {
  row = element;
}

/** What opens over the list and gives the keyboard back as it closes. */
export const OVER_THE_LIST = '[role="menu"], [role="dialog"], [role="alertdialog"]';

/** A menu or a dialog brought up from a row of the list has the keyboard. */
export function isOverListRow(): boolean {
  return row !== null && document.activeElement?.closest(OVER_THE_LIST) != null;
}

/** The keyboard was on a row that has just gone: the list is about to put it on the next one. */
function isBetweenRows(): boolean {
  return (
    (document.activeElement === document.body || isListFocused()) &&
    row?.isConnected === false &&
    row.matches('[data-focus-visible]')
  );
}

/**
 * The keyboard is busy with the conversation list, moving through its rows or typing in one of
 * its fields: a conversation that comes on screen, or finishes loading, leaves the focus there,
 * so the next arrow or letter goes where the person means it. A click still hands it over.
 */
export function isBrowsingConversations(): boolean {
  if (isInListField() || isBetweenRows()) return true;
  const active = document.activeElement;
  return (
    active instanceof HTMLElement &&
    active.matches('[data-focus-visible]') &&
    active.closest(`[${CONVERSATION_LIST_ATTRIBUTE}]`) !== null
  );
}
