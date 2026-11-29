import { useEffect } from 'react';

// WebKit goes back a page on Backspace (forward on Shift+Backspace) when the key lands
// anywhere but a field that can take text: the page itself, a button, a checkbox, or a
// read-only field such as the composer while it holds a draft. The app's pages live in the
// history, so that would leave the page behind. Text fields and the terminal's hidden text
// field keep the key.

const TEXT_INPUT_TYPES = new Set([
  'text',
  'search',
  'email',
  'url',
  'tel',
  'password',
  'number',
  'date',
  'datetime-local',
  'month',
  'time',
  'week',
]);

/** Whether Backspace typed at `target` edits text rather than reaching the browser. */
export function takesBackspace(target: EventTarget | null): boolean {
  if (target instanceof HTMLTextAreaElement) return !target.readOnly && !target.disabled;
  if (target instanceof HTMLInputElement) {
    return TEXT_INPUT_TYPES.has(target.type) && !target.readOnly && !target.disabled;
  }
  if (!(target instanceof Element)) return false;
  const editor = target.closest('[contenteditable]');
  return editor !== null && editor.getAttribute('contenteditable')?.toLowerCase() !== 'false';
}

function isBrowserBackspace(event: KeyboardEvent): boolean {
  return event.key === 'Backspace' && !event.metaKey && !event.ctrlKey && !event.altKey;
}

/** Keeps Backspace from going back a page, in every window of the app. */
export function useBackspaceGuard(): void {
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (!isBrowserBackspace(event) || takesBackspace(event.target)) return;
      event.preventDefault();
    };
    window.addEventListener('keydown', onKeyDown, true);
    return () => window.removeEventListener('keydown', onKeyDown, true);
  }, []);
}
