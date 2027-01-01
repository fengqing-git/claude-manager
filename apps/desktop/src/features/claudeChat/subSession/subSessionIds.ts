// The ids a sub-session is known by. Its parent's card and the agent there have the one its start
// was answered with, for good. Starting it again goes on in the same session (Reopen, a new tab
// from the list, the app's next launch), so that stays; a tab's own id does not. But one that took
// long to start was answered with a stand-in, which it goes by until its agent names it, and
// `/clear` or a rewind's copy goes on in another session: it is found by all it went by (`former`).
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { useChatStore } from '../chatStore';
import { leaveLink, takeLeftLink, useSubSessionStore } from './subSessionStore';

/** The session the tab's conversation is in: the one the CLI reports, else the one it starts in. */
export function conversationOf(tabId: string): string | null {
  const tab = useTerminalStore.getState().tabs[tabId];
  if (!tab) return null;
  const reported = useChatStore.getState().chats[tabId]?.sessionId ?? null;
  return reported ?? tab.resume ?? tab.newSession ?? null;
}

/** What the conversation that went by `session` has gone by since: that, and each one after it. */
export function sessionsSince(session: string): string[] {
  const { former } = useSubSessionStore.getState();
  const sessions = [session];
  for (let next = former[session]; next && !sessions.includes(next); next = former[next]) {
    sessions.push(next);
  }
  return sessions;
}

/**
 * The tab's conversation goes on in the tab `next` (a rewind's copy), where it is found by what it
 * went by until now; a sub-session is nested there under the same parent. `session` is what it goes
 * on in; without one its agent has yet to name it, and that waits with the tab.
 */
export function carrySubSession(tabId: string, next: string, session: string | undefined): void {
  const own = conversationOf(tabId);
  if (!own || own === session) return;
  const link = useSubSessionStore.getState().links[own];
  leaveLink(next, own, link && { ...link, at: Date.now() });
  if (session) takeLeftLink(next, session);
}

/** Whether the tab holds the conversation that is, or once was, `session`. */
function isKnownBy(tabId: string, session: string): boolean {
  const held = conversationOf(tabId);
  return held !== null && sessionsSince(session).includes(held);
}

/** The open tab of the account in `slot` whose conversation Claude knows by `session`. */
export function sessionTabOf(slot: number, session: string): string | null {
  const { tabs, order } = useTerminalStore.getState();
  return (order[slot] ?? []).find((id) => tabs[id] && isKnownBy(id, session)) ?? null;
}

/** The tab's own sub-sessions Claude knows by `sessions`, as tabs still open, in that order. */
export function ownTabsOf(tabId: string, sessions: readonly string[]): string[] {
  const { tabs, order } = useTerminalStore.getState();
  const slot = tabs[tabId]?.slot;
  if (slot === undefined || sessions.length === 0) return [];
  const own = (order[slot] ?? []).filter((id) => tabs[id]?.parent === tabId);
  const found = sessions.flatMap((session) => own.find((id) => isKnownBy(id, session)) ?? []);
  return [...new Set(found)];
}
