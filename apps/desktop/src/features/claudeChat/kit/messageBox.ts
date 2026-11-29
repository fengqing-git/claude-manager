const boxes = new Map<string, HTMLTextAreaElement>();

/** The Composer's field while it is on the page; the returned function forgets it again. */
export function registerMessageBox(tabId: string, element: HTMLTextAreaElement): () => void {
  boxes.set(tabId, element);
  return () => {
    if (boxes.get(tabId) === element) boxes.delete(tabId);
  };
}

/** Puts the caret in a tab's message box, from elsewhere in its view. */
export function focusMessageBox(tabId: string): void {
  boxes.get(tabId)?.focus({ preventScroll: true });
}

/** Whether `element` is the tab's own message box, not a box beside it that writes to another. */
export function isMessageBox(tabId: string, element: Element): boolean {
  return boxes.get(tabId) === element;
}
