/** What holds the window while it is open. */
const DIALOG = '[data-modal-overlay], [aria-modal="true"], [role="alertdialog"]';
/** Notifications are alert dialogs too, but they hold nothing. */
const TOASTS = '[data-toast-region]';

function openDialogs(): Element[] {
  return Array.from(document.querySelectorAll(DIALOG)).filter(
    (element) => element.closest(TOASTS) === null,
  );
}

/** Whether a dialog is open that a drop or a shortcut must not reach past. */
export function isDialogOpen(): boolean {
  return openDialogs().length > 0;
}

/** Whether `element` is in the dialog in front (the last opened), or nothing holds the window. */
export function isInFrontDialog(element: Element): boolean {
  const front = openDialogs().at(-1);
  return front === undefined || front.contains(element);
}
