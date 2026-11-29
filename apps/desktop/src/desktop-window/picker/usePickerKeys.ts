import { type RefObject, useEffect, useRef } from 'react';

export interface PickerKeys {
  isMac: boolean;
  onUp(): void;
  /** Opens the one selected folder. */
  onOpenSelected(): void;
  onAccept(): void;
  /** The folder list, which arrows pressed on the dialog itself move into. */
  grid: RefObject<HTMLDivElement | null>;
}

/** Whether a key goes up a level: Backspace, or ⌘↑ on a Mac and Alt+↑ on Windows. */
export function isUpKey(event: KeyboardEvent, isMac: boolean): boolean {
  const plain = !event.metaKey && !event.ctrlKey && !event.altKey;
  return (
    (event.key === 'Backspace' && plain) ||
    (event.key === 'ArrowUp' && (isMac ? event.metaKey : event.altKey))
  );
}

/**
 * The picker's own keys, taken before the list and the sidebar see them (so ⌘↑ goes up rather
 * than to the first row), and never from a text field: there Backspace deletes.
 */
export function usePickerKeys(dialog: HTMLElement | null, keys: PickerKeys): void {
  const latest = useRef(keys);
  latest.current = keys;

  useEffect(() => {
    if (!dialog) return;
    const listener = (event: KeyboardEvent) => {
      const target = event.target;
      if (target instanceof HTMLInputElement || target instanceof HTMLTextAreaElement) return;
      const { isMac, onUp, onOpenSelected, onAccept, grid } = latest.current;
      const plain = !event.metaKey && !event.ctrlKey && !event.altKey;
      const jump = isMac ? event.metaKey : event.altKey;
      let action: (() => void) | null = null;
      if (isUpKey(event, isMac)) action = onUp;
      else if (event.key === 'ArrowDown' && jump) action = onOpenSelected;
      else if (event.key === 'Enter' && (isMac ? event.metaKey : event.ctrlKey)) action = onAccept;
      else if (
        (event.key === 'ArrowDown' || event.key === 'ArrowUp') &&
        plain &&
        target === dialog
      ) {
        // Arrows work from the start: they move into the list as if it had the focus.
        action = () => grid.current?.focus();
      }
      if (!action) return;
      event.preventDefault();
      event.stopPropagation();
      action();
    };
    dialog.addEventListener('keydown', listener, true);
    return () => dialog.removeEventListener('keydown', listener, true);
  }, [dialog]);
}
