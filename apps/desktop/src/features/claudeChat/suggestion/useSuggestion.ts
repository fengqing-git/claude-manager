import type { KeyboardEvent } from 'react';
import { useChatStore } from '../chatStore';

interface Options {
  /** The box is empty and can take a prompt: only then is a suggestion shown. */
  isOffered: boolean;
  /** Tab or → : the suggestion goes into the box, to edit or send. */
  onTake: (text: string) => void;
  /** Enter: the suggestion is sent as if typed; `now` with ⌘ or Ctrl, as for a typed prompt. */
  onSend: (text: string, now: boolean) => void;
}

export interface Suggestion {
  /** What the box shows dim; null while nothing is offered. */
  text: string | null;
  /** Tab, →, Enter and Esc act on a shown suggestion; true when the key was taken. */
  onKeyDown: (event: KeyboardEvent<HTMLTextAreaElement>) => boolean;
  /** The box now holds `value`: once anything is typed the suggestion goes, as in the terminal. */
  onTyped: (value: string) => void;
  /** An input method starts composing, which is typing too. */
  dismiss: () => void;
}

/**
 * Claude Code's guess at the next prompt, offered in the tab's empty message box as in the
 * terminal. Keys a composing input method holds are the caller's to leave alone.
 */
export function useSuggestion(tabId: string, { isOffered, onTake, onSend }: Options): Suggestion {
  const suggestion = useChatStore((state) => state.chats[tabId]?.suggestion ?? null);
  const text = isOffered ? suggestion : null;
  const dismiss = () => {
    if (suggestion !== null) useChatStore.getState().dismissSuggestion(tabId);
  };

  const onKeyDown = (event: KeyboardEvent<HTMLTextAreaElement>): boolean => {
    if (text === null) return false;
    const hasModifier = event.metaKey || event.ctrlKey || event.altKey;
    if ((event.key === 'Tab' || event.key === 'ArrowRight') && !event.shiftKey && !hasModifier) {
      event.preventDefault();
      dismiss();
      onTake(text);
      return true;
    }
    if (event.key === 'Enter' && !event.shiftKey && !event.altKey) {
      event.preventDefault();
      dismiss();
      onSend(text, event.metaKey || event.ctrlKey);
      return true;
    }
    if (event.key === 'Escape' && !event.shiftKey && !hasModifier) {
      // Taken here, so the chat's own Esc (stop, refuse) does not act on the same press.
      event.preventDefault();
      dismiss();
      return true;
    }
    return false;
  };

  const onTyped = (value: string) => {
    if (value !== '') dismiss();
  };

  return { text, onKeyDown, onTyped, dismiss };
}
