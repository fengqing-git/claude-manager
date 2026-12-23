// Which of a chat tab's two sides is on screen: its conversation, running or over, or its
// terminal. One that went to Claude Desktop, or is on its way there, is neither running nor over
// here: the tab says where it is instead.
import { useCallback, useSyncExternalStore } from 'react';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { endedSession } from '@/features/claudeChat/ownSession';
import { hasConversation, isChatOver, isChatShown } from '@/features/claudeChat/stopped/endedChat';
import { hasGoneToDesktop } from '@/features/continueInDesktop/goneToDesktop';
import { useMoves } from '@/features/continueInDesktop/moves';
import { onHeldHostChange } from './chatHosts';
import type { TerminalTab } from './terminalStore';

export interface ShownChat {
  /** The conversation is over, and what was said in it is there to read. */
  isOver: boolean;
  /** The conversation is on screen, running or over. */
  isShown: boolean;
  /** The tab ended with a conversation to go on with, and nothing of it is held here. */
  isUnread: boolean;
}

const NONE: ShownChat = { isOver: false, isShown: false, isUnread: false };

function useIsForDesktop(tab: TerminalTab | null, session: string | null): boolean {
  const id = tab?.id;
  const subscribe = useCallback(
    (changed: () => void) => onHeldHostChange((changedId) => changedId === id && changed()),
    [id],
  );
  const isGone = useSyncExternalStore(subscribe, () => tab !== null && hasGoneToDesktop(tab));
  const isHanding = useMoves(
    ({ moves }) =>
      session !== null &&
      Object.values(moves).some(
        (move) =>
          move.slot === tab?.slot && move.session === session && move.step.kind === 'handing',
      ),
  );
  return isGone || isHanding;
}

export function useShownChat(tab: TerminalTab | null): ShownChat {
  const isOver = useChatStore((state) => tab !== null && isChatOver(tab, state.chats[tab.id]));
  const isShown = useChatStore((state) => tab !== null && isChatShown(tab, state.chats[tab.id]));
  const isHeld = useChatStore((state) => tab !== null && hasConversation(state.chats[tab.id]));
  const hasEarlier = useChatStore(
    (state) => tab !== null && (state.viewers[tab.id]?.viewer.earlier ?? null) !== null,
  );
  const session = tab && endedSession(tab);
  const isForDesktop = useIsForDesktop(tab, session);
  if (isForDesktop) return NONE;
  const hasEnded = tab?.chat === true && tab.phase === 'exited' && tab.held?.kind !== 'takenOver';
  return {
    isOver,
    isShown,
    isUnread: hasEnded && !isHeld && (session !== null || hasEarlier),
  };
}
