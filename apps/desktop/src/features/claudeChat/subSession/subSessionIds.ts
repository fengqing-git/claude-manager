// The id Claude knows a sub-session by: the Claude Code session it was started under, given to the
// CLI with `--session-id` before it ran. Starting it again goes on in that session (Reopen, a new
// tab from the list, the app's next launch), so the id stays; a tab's own id does not. After
// `/clear` the tab holds a new session, whose link carries the first one's id along.
import { type TerminalTab, useTerminalStore } from '@/features/terminal/terminalStore';
import { useChatStore } from '../chatStore';
import { keepLink, useSubSessionStore } from './subSessionStore';

/** The session the tab's conversation is in: the one the CLI reports, else the one it starts in. */
export function conversationOf(tabId: string): string | null {
  const tab = useTerminalStore.getState().tabs[tabId];
  if (!tab) return null;
  const reported = useChatStore.getState().chats[tabId]?.sessionId ?? null;
  return reported ?? tab.resume ?? tab.newSession ?? null;
}

/** The id Claude is given for a sub-session's tab, and finds it by again. */
export function subSessionIdOf(tabId: string): string {
  const session = conversationOf(tabId);
  if (!session) return tabId;
  return useSubSessionStore.getState().links[session]?.id ?? session;
}

/**
 * The tab's conversation goes on in `session`, another tab's (a rewind's copy): a sub-session is
 * nested there under the same parent, and keeps the id Claude knows it by.
 */
export function carrySubSession(tabId: string, session: string): void {
  const own = conversationOf(tabId);
  const link = own ? useSubSessionStore.getState().links[own] : undefined;
  if (!own || !link || own === session) return;
  keepLink(session, { parent: link.parent, title: link.title, at: Date.now(), id: link.id ?? own });
}

/** The open tab among `tabs` that `id` names: by the sub-session's id, or by the tab's own. */
export function tabNamed(tabs: readonly TerminalTab[], id: string): TerminalTab | undefined {
  return tabs.find((tab) => subSessionIdOf(tab.id) === id) ?? tabs.find((tab) => tab.id === id);
}
