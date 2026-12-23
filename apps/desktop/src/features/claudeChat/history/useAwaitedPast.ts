import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { ChatItem } from '../chatModel';
import { useChatStore } from '../chatStore';
import { type PastProblem, pastOf } from '../viewer/chatViewer';
import { PLACED } from '../viewer/daemonState';

/** Rows that wait for the past with the view: where the session runs, and that it was taken up. */
export function isAside(item: ChatItem): boolean {
  return item.kind === 'worktree' || (item.kind === 'notice' && PLACED.includes(item.code));
}

/** What a past still asked for can be kept away by. */
export type AwaitedProblem = Exclude<PastProblem, 'ended'>;

/**
 * How the past of a conversation that has nothing else to show stands: on its way, or what keeps
 * it away. Null once there is something to show, for a conversation without a past, and for one
 * that is over.
 */
export function useAwaitedPast(tabId: string): 'loading' | AwaitedProblem | null {
  // A tab opened on a saved session has a past before the daemon's first word of it.
  const takesUp = useTerminalStore((state) => state.tabs[tabId]?.resume !== undefined);
  return useChatStore((state) => {
    const chat = state.chats[tabId];
    if (!chat || chat.isRunning || !chat.items.every(isAside)) return null;
    const viewer = state.viewers[tabId]?.viewer;
    const isUnheard = takesUp && viewer?.epoch === null;
    const past = pastOf(viewer);
    if (past === 'ended') return null;
    return past ?? (chat.isLoadingHistory || isUnheard ? 'loading' : null);
  });
}
