// What is said of a conversation that has not begun, for its program waits in the terminal: by the
// question there, or, where nobody could read what it asks, that it stays there.
import { useTranslation } from 'react-i18next';
import { useChatStore } from '../chatStore';
import { useHasTabTerminal, useProgramName } from '../tabProvider';
import { startPromptKind } from './startPromptKind';

export interface StartPromptWords {
  what: string;
  /** What to do, and what becomes of the chat meanwhile. */
  hint: string;
  /** On the button that goes to the terminal. */
  action: string;
}

/** Null while nothing holds the conversation there. */
export function useStartPromptWords(chatKey: string): StartPromptWords | null {
  const { t } = useTranslation();
  const program = useProgramName(chatKey);
  const hasTerminal = useHasTabTerminal(chatKey);
  const prompt = useChatStore((state) => state.chats[chatKey]?.startPrompt);
  if (!prompt || !hasTerminal) return null;
  const kind = startPromptKind(prompt);
  return {
    what: t(`chat.startPrompt.${kind}.what`, { program }),
    hint: t(`chat.startPrompt.${kind}.hint`),
    action: t(`chat.startPrompt.${kind}.action`),
  };
}
