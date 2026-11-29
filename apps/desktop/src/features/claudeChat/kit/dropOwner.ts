// Files dropped on the window go to the message box on screen. A second box can show beside the
// chat's own (a task's, inside its card); it takes a drop only while the focus is in it, and then
// the chat's box leaves that drop alone.

/** The attribute that marks such a box. */
export const DROP_OWNER = 'data-drop-owner';

/** The marked box holding the focus, if any. */
export function focusedDropOwner(): Element | null {
  return document.activeElement?.closest(`[${DROP_OWNER}]`) ?? null;
}

/** Whether a marked box other than `target` holds the focus, and so the drop. */
export function isDropClaimedElsewhere(target: Element | null): boolean {
  const owner = focusedDropOwner();
  if (owner === null) return false;
  return target === null || !(owner.contains(target) || target.contains(owner));
}
