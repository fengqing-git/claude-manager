// The shared notes folder of a group of sessions: the conversation at the top and every
// sub-session under it, however deep. It lives in the account's Linux, outside the repository,
// named after the top conversation's session; the bridge makes it (guest/claude-gui/notes.py) and
// keeps it while any session of the group exists, so each one it hears of is named to it.
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { ask, send } from '../chatRoute';
import { useChatStore } from '../chatStore';
import { useSubSessionStore } from './subSessionStore';

/** An answer slower than this goes without the folder: the sub-session starts all the same. */
const NOTES_TIMEOUT_MS = 5000;
const SESSION_ID = /^[A-Za-z0-9][\w-]{0,127}$/;
const MAX_HOPS = 16;

export interface SessionNotes {
  /** The session of the conversation at the top of the group. */
  group: string;
  /** Absolute Linux path. */
  path: string;
}

/** The group each sub-session started in this window belongs to, by tab. */
const groups = new Map<string, string>();

/** The top of the group a tab's conversation is in: by its links, up from its own session. */
export function groupOf(tabId: string): string | null {
  const known = groups.get(tabId);
  if (known) return known;
  let session = useChatStore.getState().chats[tabId]?.sessionId ?? null;
  if (!session || !SESSION_ID.test(session)) return null;
  const { links } = useSubSessionStore.getState();
  const seen = new Set([session]);
  for (let hop = 0; hop < MAX_HOPS; hop += 1) {
    const parent: string | undefined = links[session]?.parent;
    if (!parent || seen.has(parent)) break;
    seen.add(parent);
    session = parent;
  }
  return session;
}

/**
 * The group's notes folder, asked of the tab's bridge, which makes it the first time; null when
 * the tab has no session yet or the bridge could not.
 */
export async function notesFor(tabId: string): Promise<SessionNotes | null> {
  const group = groupOf(tabId);
  if (!group) return null;
  const answer = await ask(tabId, { type: 'notes_folder', group }, NOTES_TIMEOUT_MS);
  return answer?.type === 'notes_folder' ? { group, path: answer.path } : null;
}

/** A sub-session opened from `parent`: it is in the parent's group. */
export function joinGroup(child: string, group: string): void {
  groups.set(child, group);
}

/** A sub-session's session is known: the bridge keeps the group's folder while it exists. */
export function noteMember(tabId: string, session: string): void {
  const group = groups.get(tabId);
  if (!group || group === session || !SESSION_ID.test(session)) return;
  if (!useTerminalStore.getState().tabs[tabId]) return;
  send(tabId, { type: 'notes_member', group, session });
}

export function forgetGroup(tabId: string): void {
  groups.delete(tabId);
}
