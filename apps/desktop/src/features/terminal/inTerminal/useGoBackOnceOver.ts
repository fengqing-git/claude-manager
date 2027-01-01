import { useEffect } from 'react';
import { sharesConversations } from '@/features/claudeChat/provider';
import { goBackToChat } from '../besideChat';
import type { TerminalTab } from '../terminalStore';

/**
 * A terminal that had the conversation to itself, and that the person ended, leads back to the
 * chat by itself. One that failed stays, for what it says, and so does one that stopped with its
 * account.
 */
export function useGoBackOnceOver(tab: TerminalTab): void {
  const { id, continues, phase, exitCode, endedByStop } = tab;
  const isOver =
    continues !== undefined &&
    !sharesConversations(continues.provider) &&
    phase === 'exited' &&
    exitCode === 0 &&
    !endedByStop;
  useEffect(() => {
    if (isOver) goBackToChat(id);
  }, [isOver, id]);
}
