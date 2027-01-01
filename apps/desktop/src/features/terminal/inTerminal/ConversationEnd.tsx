import type { ComponentType, ReactNode } from 'react';
import { useEffect } from 'react';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { sharesConversations } from '@/features/claudeChat/provider';
import type { TabEndProps } from '../tabEnd';
import type { TerminalTab } from '../terminalStore';
import { InTerminalBar } from './InTerminalBar';
import { endReturn, useIsInTerminal, useReturn } from './whereabouts';

export interface ConversationEndProps extends TabEndProps {
  tab: TerminalTab;
  note?: ReactNode;
  /** What says of any other tab why it is over. */
  otherwise: ComponentType<TabEndProps & { tab: TerminalTab; note?: ReactNode }>;
  /** The account's Linux runs. */
  isRunning: boolean;
  /** There is no conversation above it. */
  isAlone?: boolean;
}

/**
 * Where a chat tab that is over says so. One whose conversation went on in a terminal says that
 * instead, and goes on by itself once the terminal is over: unless something waits to be sent,
 * which the person sends by going on, or the account stopped with it.
 */
export function ConversationEnd({
  otherwise: End,
  isRunning,
  isAlone = false,
  ...end
}: ConversationEndProps) {
  const { tab, isChecking = false, onReopen } = end;
  const isThere = useIsInTerminal(tab);
  const how = useReturn(tab.id);
  const isWaiting = useChatStore((state) => (state.chats[tab.id]?.waiting.length ?? 0) > 0);
  const goesOn = how === 'asked' || (how === 'over' && isRunning && !isWaiting);
  const isDue = !isThere && goesOn && !isChecking && !sharesConversations(tab.provider);

  // biome-ignore lint/correctness/useExhaustiveDependencies: once, whichever `onReopen` that is
  useEffect(() => {
    if (!isDue) return;
    endReturn(tab.id);
    onReopen();
  }, [isDue, tab.id]);

  if (isThere || isDue) {
    return (
      <InTerminalBar
        tab={tab}
        isReturning={isDue || how === 'asked'}
        isAlone={isAlone}
        onClose={end.onClose}
      />
    );
  }
  return <End {...end} />;
}
