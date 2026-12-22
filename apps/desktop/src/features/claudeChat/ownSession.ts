// The session a chat tab's own conversation is saved in, kept on the tab so that starting the tab
// again (Reopen, Retry, a fallback to the plain terminal) takes it up instead of starting empty.
import { type TerminalTab, useTerminalStore } from '@/features/terminal/terminalStore';
import type { ChatState } from './chatModel';
import { useChatStore } from './chatStore';
import { isStandIn } from './viewer/daemonLink';

/**
 * The session the tab's conversation is saved in, or null. The CLI writes a session's file once
 * something is said in it; a fork's past is the original's until something new is said there,
 * and the original is never a fork's own, so taking it up never writes into it.
 */
export function ownSession(
  chat: ChatState,
  tab: Pick<TerminalTab, 'fork' | 'resume'>,
): string | null {
  if (!chat.sessionId || (tab.fork && chat.sessionId === tab.resume)) return null;
  const hasSent = chat.items.some(
    (item) => item.kind === 'user' && !(tab.fork && item.id.startsWith('history-')),
  );
  return hasSent ? chat.sessionId : null;
}

/**
 * The session a chat tab that ended, or could not start, takes up again: its own once something
 * was said in it, or the one it was opened with; null for one that never held a conversation of
 * its own.
 */
export function endedSession(tab: TerminalTab): string | null {
  if (!tab.chat || tab.kind !== 'claude') return null;
  if (tab.phase !== 'exited' && tab.phase !== 'failed') return null;
  const chat = useChatStore.getState().chats[tab.id];
  return (chat ? ownSession(chat, tab) : null) ?? (tab.fork ? null : (tab.resume ?? null));
}

/**
 * The tab holds its own session from the first thing said in it, and each one after `/clear`. A
 * fork the daemon runs goes by a stand-in until its plugin names it, which is never held.
 */
export function holdOwnSession(tabId: string): void {
  const chat = useChatStore.getState().chats[tabId];
  const tab = useTerminalStore.getState().tabs[tabId];
  const session = chat && tab ? ownSession(chat, tab) : null;
  if (session && !isStandIn(tabId, session)) {
    useTerminalStore.getState().holdSession(tabId, session);
  }
}
