// What the rest of the chat keeps following on a tab on the daemon's engine, as it follows the
// app's own bridge: each message and each turn's end for sub-sessions, the session's title and
// own id, the folder's past sessions, the worktree the session's directory is in. Only what
// events added counts; a snapshot is the past, already followed or never seen live.
import type { ChatDesktop } from '@/ipc/types';
import type { ChatPane } from '../chatModel';
import { useChatStore } from '../chatStore';
import { refreshSessions } from '../history/historyActions';
import { holdOwnSession } from '../ownSession';
import { rememberSessionEffort } from '../prefs/sessionEffort';
import type { RewindPoint } from '../rewind/rewindActions';
import { askSessionTitle } from '../sessionTitle';
import { followSubSessionEvent } from '../subSession/subSessionActions';
import { isRecord } from '../wireValues';
import { noteLaunchTookMessage } from '../worktree/worktreeLaunch';
import { followHello, followSession } from '../worktree/worktreeSession';
import { linkOf } from './daemonLink';
import { withView } from './daemonState';
import { changeDaemonChat, daemonChatOf } from './daemonStore';
import { activateView, setViewRewind, showViewPane } from './viewState';

export type AddedItem =
  | { kind: 'user'; text: string; images: number }
  | { kind: 'turnEnd'; reason: string };

/**
 * The items the events from `before` up to `upTo` added, in order: what is followed live. Events
 * past a gap are left for the watch that fills it.
 */
export function itemsAddedIn(source: unknown, before: number, upTo: number): AddedItem[] {
  const events = isRecord(source) && Array.isArray(source.events) ? source.events : [];
  const added: AddedItem[] = [];
  for (const event of events) {
    if (!isRecord(event) || typeof event.seq !== 'number') continue;
    if (event.seq < before || event.seq >= upTo) continue;
    const body = isRecord(event.body) ? event.body : null;
    if (body?.kind !== 'itemAdded' || !isRecord(body.item) || !isRecord(body.item.body)) continue;
    const item = body.item.body;
    if (item.kind === 'user' && typeof item.text === 'string') {
      added.push({
        kind: 'user',
        text: item.text,
        images: Array.isArray(item.images) ? item.images.length : 0,
      });
    } else if (item.kind === 'turnEnd') {
      added.push({ kind: 'turnEnd', reason: typeof item.reason === 'string' ? item.reason : '' });
    }
  }
  return added;
}

/** The contract's words for how a turn ended, as the bridge's `turn_end` says them. */
const REASONS: Readonly<Record<string, string>> = {
  done: 'answer',
  stopped: 'aborted',
  error: 'error',
};

export function followAdded(tabId: string, added: readonly AddedItem[]): void {
  for (const item of added) {
    if (item.kind === 'user') {
      // Whatever sent it, the daemon typed it into the terminal's box.
      const event = { kind: 'user' as const, text: item.text, origin: 'composer', images: 0 };
      holdOwnSession(tabId);
      noteLaunchTookMessage(tabId);
      // The conversation moved on: going back to before a prompt is no longer on offer.
      useChatStore.getState().setPendingRewind(tabId, null);
      followSession(tabId, event);
      followSubSessionEvent(tabId, { ...event, images: item.images });
    } else {
      const reason = REASONS[item.reason] ?? 'other';
      followSubSessionEvent(tabId, { kind: 'turn_end', turn: '', reason, detail: '' });
      // Taken up again later, the session starts at the effort it ran at.
      const chat = useChatStore.getState().chats[tabId];
      if (chat) rememberSessionEffort(chat.sessionId, chat.effort);
      // Claude Code names a session after its first turns.
      askSessionTitle(tabId);
    }
  }
}

interface Restored {
  pane: ChatPane | null;
  rewind: RewindPoint | null;
}

/** What a tab put back showed, for when its conversation shows again. */
const restored = new Map<string, Restored>();

export function restoreView(tabId: string, view: Restored): void {
  restored.set(tabId, view);
}

/** Links that already asked what a session's view asks once it is up. */
const asked = new WeakSet<object>();

/** A snapshot came: the chat shows, and what the view asks a session is asked. */
export function followOpened(tabId: string): void {
  const state = daemonChatOf(tabId);
  const link = linkOf(tabId);
  if (!state || !link) return;
  if (state.view.phase !== 'active' && state.view.phase !== 'unavailable') {
    const back = restored.get(tabId);
    restored.delete(tabId);
    changeDaemonChat(tabId, (tab) =>
      withView(tab, (view) =>
        setViewRewind(showViewPane(activateView(view), back?.pane ?? 'chat'), back?.rewind ?? null),
      ),
    );
  }
  if (asked.has(link)) return;
  asked.add(link);
  refreshSessions(tabId);
  askSessionTitle(tabId);
  holdOwnSession(tabId);
}

/** What only the desktop shows changed: the session's directory and its worktree base. */
export function followDesktop(tabId: string, was: ChatDesktop | null, now: ChatDesktop): void {
  if (was === null) {
    const base = isRecord(now) ? now.baseRef : undefined;
    followHello(tabId, base === 'fresh' || base === 'head' ? base : null);
  }
  const cwd = isRecord(now) && typeof now.sessionCwd === 'string' ? now.sessionCwd : null;
  const wasCwd = isRecord(was) && typeof was.sessionCwd === 'string' ? was.sessionCwd : null;
  if (cwd !== null && cwd !== wasCwd) followSession(tabId, { kind: 'cwd', cwd });
}
