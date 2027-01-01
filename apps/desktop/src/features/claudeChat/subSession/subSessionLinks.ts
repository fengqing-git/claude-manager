// What follows sub-sessions as they live: the link to the parent kept by the CLI's session ids
// once both are known, what a conversation went by before and the tab it went on in (`/clear`), and
// the title of one put back nested after its page loaded again. Which tab is nested where, the list
// says (`subSessionPlaces.ts`).
import { type TerminalTab, useTerminalStore } from '@/features/terminal/terminalStore';
import { useChatStore } from '../chatStore';
import { conversationTitle } from './subSessionActions';
import {
  keepLink,
  moveLink,
  nameSubSession,
  noteFormer,
  noteWentOn,
  takeLeftLink,
  useSubSessionStore,
} from './subSessionStore';

const terminal = () => useTerminalStore.getState();
const chats = () => useChatStore.getState().chats;

const seenSessions = new Map<string, string | null>();
let isFollowing = false;

/** The title kept with `session`'s link, for a tab that has none (its page loaded again). */
function nameFromLink(tabId: string, session: string): void {
  const { links, titles } = useSubSessionStore.getState();
  const title = links[session]?.title;
  // A link kept after the title was lost holds the folder's name, which would hide a better title.
  if (title === terminal().tabs[tabId]?.title) return;
  if (!titles[tabId] && title) nameSubSession(tabId, title);
}

function link(child: TerminalTab, parent: string): void {
  const childSession = chats()[child.id]?.sessionId;
  const parentSession = chats()[parent]?.sessionId;
  if (!childSession) return;
  // Before the link is kept again, which would otherwise keep where it works as its title.
  nameFromLink(child.id, childSession);
  if (!parentSession) return;
  const title = conversationTitle(child.id);
  keepLink(childSession, { parent: parentSession, title, at: Date.now() });
}

/**
 * What the tab's conversation went by until it was heard of here: it may have gone on in another
 * while the app was away. What a fork was made from is another conversation.
 */
function lastKnown({ standIn, fork, resume, newSession }: TerminalTab): string | undefined {
  return standIn ?? (fork ? undefined : (resume ?? newSession));
}

/** A tab now names a session: its link to its parent's, and those of its sub-sessions, are kept. */
function relink(tabId: string, session: string, previous: string | null): void {
  const { tabs } = terminal();
  const tab = tabs[tabId];
  if (!tab) return;
  takeLeftLink(tabId, session);
  const before = previous ?? lastKnown(tab);
  if (before) noteFormer(before, session);
  // Its agent named it.
  if (tab.standIn && tab.standIn !== session) moveLink(tab.standIn, session);
  if (previous && previous !== tab.standIn) noteWentOn(previous, tabId);
  if (tab.parent) link(tab, tab.parent);
  for (const child of Object.values(tabs)) if (child.parent === tabId) link(child, tabId);
}

/** Watches which session each tab holds, from now on. */
export function followSubSessions(): void {
  if (isFollowing) return;
  isFollowing = true;
  useChatStore.subscribe((state) => {
    for (const [tabId, chat] of Object.entries(state.chats)) {
      const session = chat.sessionId;
      const previous = seenSessions.get(tabId) ?? null;
      if (previous === session) continue;
      seenSessions.set(tabId, session);
      if (session) relink(tabId, session, previous);
    }
    for (const tabId of seenSessions.keys()) if (!state.chats[tabId]) seenSessions.delete(tabId);
  });
}
