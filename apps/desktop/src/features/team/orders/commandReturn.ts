import type { KeyboardEvent } from 'react';

/** Whether a key press is ⌘Return (Ctrl+Enter on Windows), which sends a form from any field. */
export const isCommandReturn = (event: KeyboardEvent): boolean =>
  event.key === 'Enter' && (event.metaKey || event.ctrlKey) && !event.nativeEvent.isComposing;

/** A key handler that sends with ⌘Return, once: nothing while the last send is under way. */
export function submitOnCommandReturn(send: () => void, isPending = false) {
  return (event: KeyboardEvent) => {
    if (!isCommandReturn(event)) return;
    event.preventDefault();
    if (!isPending) send();
  };
}
