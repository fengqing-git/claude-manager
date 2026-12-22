import { useSyncExternalStore } from 'react';
import { isDialogOpen } from './isDialogOpen';

/** Dialogs stand beside the app in the page's body; what is in the app changes all the time. */
function onDialogs(listener: () => void): () => void {
  const observer = new MutationObserver(listener);
  observer.observe(document.body, { childList: true });
  return () => observer.disconnect();
}

/** Whether a dialog holds the window, as dialogs come and go. */
export function useDialogOpen(): boolean {
  return useSyncExternalStore(onDialogs, isDialogOpen);
}
