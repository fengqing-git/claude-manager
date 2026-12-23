// The conversations the person closed in this window: the last of them can be taken up again, then
// the one before it, and so on. Kept while the app runs.
import { create } from 'zustand';
import { useChatStore } from '@/features/claudeChat/chatStore';
import { ownSession } from '@/features/claudeChat/ownSession';
import { isRecordGone } from '@/features/claudeChat/recovery/goneRecords';
import { isStandIn } from '@/features/claudeChat/viewer/daemonLink';
import { lastUsed } from './tabRecency';
import { type TerminalTab, useTerminalStore } from './terminalStore';

export interface ClosedConversation {
  session: string;
  /** The project folder its tab was in. */
  cwd: string;
}

/** For each account; the oldest go first. */
const MAX_CLOSED = 50;

/** By account slot, the one closed last at the end. */
export const useClosedConversations = create<Record<number, readonly ClosedConversation[]>>()(
  () => ({}),
);

/** What the tab's conversation is taken up by; null for a shell, and where nothing was said. */
function sessionToReopen(tab: TerminalTab): string | null {
  if (tab.kind !== 'claude' || !tab.chat || isRecordGone(tab)) return null;
  const chat = useChatStore.getState().chats[tab.id];
  const own = chat ? ownSession(chat, tab) : null;
  if (own) return isStandIn(tab.id, own) ? null : own;
  const resumed = tab.fork ? null : (tab.resume ?? null);
  // Cleared since, it is on a new conversation, in which nothing was said.
  return chat?.sessionId && chat.sessionId !== resumed ? null : resumed;
}

const without = (closed: readonly ClosedConversation[] | undefined, session: string) =>
  (closed ?? []).filter((one) => one.session !== session);

/**
 * The person closes these tabs, which are still there. Of several closed at once, the one looked
 * at last comes back first.
 */
export function noteClosed(ids: readonly string[]): void {
  const { tabs } = useTerminalStore.getState();
  const going = ids.flatMap((id) => tabs[id] ?? []).sort((a, b) => lastUsed(a) - lastUsed(b));
  for (const tab of going) {
    const session = sessionToReopen(tab);
    if (!session) continue;
    useClosedConversations.setState((state) => ({
      [tab.slot]: [...without(state[tab.slot], session), { session, cwd: tab.cwd }].slice(
        -MAX_CLOSED,
      ),
    }));
  }
}

/** A tab has the conversation again, or it was deleted: there is nothing to go back to. */
export function forgetClosed(session: string): void {
  for (const [slot, closed] of Object.entries(useClosedConversations.getState())) {
    const left = without(closed, session);
    if (left.length < closed.length) useClosedConversations.setState({ [slot]: left });
  }
}

// Taken up again whichever way, in a copy of its own too, it is not a closed one any more.
useTerminalStore.subscribe((state, previous) => {
  if (state.tabs === previous.tabs) return;
  for (const tab of Object.values(state.tabs)) {
    if (tab.resume && previous.tabs[tab.id]?.resume !== tab.resume) forgetClosed(tab.resume);
  }
});

/** By account slot, every conversation its list has had. */
const listed = new Map<number, Set<string>>();

/** The account's list has these: one it lacks later was deleted, wherever that was done. */
export function noteListed(slot: number, sessions: Iterable<string>): void {
  listed.set(slot, new Set([...(listed.get(slot) ?? []), ...sessions]));
}

export const wasListed = (slot: number, session: string) => listed.get(slot)?.has(session) === true;

/** The account was deleted, or, for tests, as when the app opens. */
export function forgetAllClosed(slot?: number): void {
  if (slot === undefined) {
    useClosedConversations.setState({}, true);
    listed.clear();
  } else {
    useClosedConversations.setState({ [slot]: [] });
    listed.delete(slot);
  }
}
