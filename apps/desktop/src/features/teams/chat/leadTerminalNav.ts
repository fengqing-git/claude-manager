import { useCallback } from 'react';
import { useTerminalOpener } from '@/features/claudeChat/terminalOpeners';
import { useTeamsNav } from '../useTeamsNav';

/** Opens goal `goal`'s 監工 terminal in its sheet, a step back can undo. */
export function useOpenLeadTerminal(goal: string): () => void {
  const go = useTeamsNav();
  return useCallback(() => go({ terminal: goal }, { push: true }), [go, goal]);
}

/**
 * The goal's conversation shows its terminal in the sheet: every "show the terminal" of the chat
 * under `chatKey` (a card that moved there, a command that draws there) opens it.
 */
export function useLeadTerminalOpener(chatKey: string, goal: string): () => void {
  const open = useOpenLeadTerminal(goal);
  useTerminalOpener(chatKey, open);
  return open;
}
