import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { ChatItem } from '../chatModel';
import { useChatStore } from '../chatStore';
import { type PastProblem, pastOf } from '../viewer/chatViewer';

/** Rows that wait for the past with the view: where the session runs, and that it was taken up. */
function isAside(item: ChatItem): boolean {
  return item.kind === 'worktree' || (item.kind === 'notice' && item.code === 'host_ended');
}

/**
 * How the past of a conversation that has nothing else to show stands: on its way, or what keeps
 * it away. Null once there is something to show, and for a conversation without a past.
 */
export function useAwaitedPast(tabId: string): 'loading' | PastProblem | null {
  // A tab opened on a saved session has a past before the daemon's first word of it.
  const takesUp = useTerminalStore((state) => state.tabs[tabId]?.resume !== undefined);
  return useChatStore((state) => {
    const chat = state.chats[tabId];
    if (!chat || chat.isRunning || !chat.items.every(isAside)) return null;
    const viewer = state.viewers[tabId]?.viewer;
    const isUnheard = takesUp && viewer?.epoch === null;
    return pastOf(viewer) ?? (chat.isLoadingHistory || isUnheard ? 'loading' : null);
  });
}
