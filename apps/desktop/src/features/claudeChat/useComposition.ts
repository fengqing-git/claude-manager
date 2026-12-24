// A message box while an input method writes in it. Set its value then, and WebKit and Chrome let
// go of the letters: they stay in the box as they are, and the word chosen for them comes after
// them. So the field keeps its own text until the word is there; the draft has each change at once.
import { useState } from 'react';
import { readDraft, setDraftText } from './draft/draftStore';

/** What stands ahead of the text both hold, in each; null when they differ in anything else. */
function aheadIn(field: string, draft: string): { field: string; draft: string } | null {
  if (draft.endsWith(field)) {
    return { field: '', draft: draft.slice(0, draft.length - field.length) };
  }
  // A draft emptied, as by Send, did not lose only its start.
  if (draft === '' || !field.endsWith(draft)) return null;
  return { field: field.slice(0, field.length - draft.length), draft: '' };
}

/**
 * What a field with letters in it shows: its own text while the draft differs only ahead of that,
 * as once a message came back to the box, or left it for having gone after all.
 */
export function shownWhileComposing(field: string, draft: string): string {
  return aheadIn(field, draft) ? field : draft;
}

/** The draft once a field that held `field` holds `typed`: what changed ahead of it stays so. */
export function draftAfter(field: string, draft: string, typed: string): string {
  const ahead = aheadIn(field, draft);
  if (!ahead || !typed.startsWith(ahead.field)) return typed;
  return ahead.draft + typed.slice(ahead.field.length);
}

export interface Composition {
  /** What the field shows. */
  shown: string;
  /** An input method has letters in the field. */
  isOpen: boolean;
  begin: (element: HTMLTextAreaElement) => void;
  /** The field changed. `isDone`: no letters are left in it, so what waited goes in. */
  take: (element: HTMLTextAreaElement, isDone: boolean) => void;
}

/** Between a message box's field and its draft, whose text is `text`. */
export function useComposition(draftKey: string, text: string): Composition {
  // What the field holds while there are letters in it.
  const [field, setField] = useState<string | null>(null);
  const shown = field === null ? text : shownWhileComposing(field, text);
  // The letters went as the draft was replaced: Chrome sends no `compositionend` for that.
  if (field !== null && shown !== field) setField(null);

  return {
    shown,
    isOpen: field !== null,
    begin: (element) => setField(element.value),
    take(element, isDone) {
      const { value, selectionStart, selectionEnd } = element;
      const draft = field === null ? value : draftAfter(field, readDraft(draftKey).text, value);
      setField(isDone ? null : value);
      setDraftText(draftKey, draft);
      if (!isDone || draft === value) return;
      // Changed in the field itself, so the caret stays behind the word just chosen.
      const shift = draft.length - value.length;
      element.value = draft;
      element.setSelectionRange(selectionStart + shift, selectionEnd + shift);
    },
  };
}
