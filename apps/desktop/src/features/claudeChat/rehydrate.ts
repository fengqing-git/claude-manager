// A held chat tab put back after the app came back (docs/daemon-chat/hosting.md, 前端改動). Its
// conversation is rebuilt from its bridge's log, split by the record's `seenSeq`: lines the app
// had taken in before only rebuild the state, sending nothing and starting nothing; lines that
// came while it was away are taken as live, so reports, titles and notices catch up, but a
// `ready` while `claude` runs only watches it again. Once live, what the view asks a session is
// asked again. A log cut short loads the past as a resume does, then takes only what came after
// the last turn's end. A host that ended leaves the tab to carry on with a resume.
import { useTerminalStore } from '@/features/terminal/terminalStore';
import type { ChatHost } from '@/ipc/types';
import { hasBridge, send } from './bridgeRegistry';
import {
  askSessionState,
  type ChatLaunch,
  type ChatLink,
  type LinePhase,
  type Rejoin,
  rejoinChatBridge,
  showChatPane,
} from './bridgeSession';
import type { ChatItem } from './chatModel';
import { useChatStore } from './chatStore';
import { beginResumeRequest } from './history/historyStore';
import { type ChatRecord, parseChatRecord } from './hosting/chatRecord';
import { isEndedBy, noteHostEnded } from './hosting/hostEnded';
import { putBackDraft, putBackInBox, putBackOutbox, waitingFromRecord } from './hosting/putBack';
import { holdRecord, releaseRecord } from './hosting/recordSync';
import { currentSeam } from './hosting/seamState';
import type { HostSeam } from './hostSeam';
import type { BridgeMessage, ChatEvent } from './protocol';
import { deliverWaiting } from './queue/waitingQueue';
import { logChatTab } from './sessionLog';
import {
  followSubSessionEvent,
  restoreAsked,
  takeAppRequest,
} from './subSession/subSessionActions';
import { restoreDaemonRecord } from './viewer/daemonRestore';
import { followHello, followSession } from './worktree/worktreeSession';

const NO_LAUNCH: ChatLaunch = {
  resume: null,
  fork: false,
  claim: null,
  mode: null,
  worktree: null,
};

type Replayed = { message: BridgeMessage; seq: number };

const isTurnEnd = (entry: Replayed) =>
  entry.message.type === 'event' && entry.message.event.kind === 'turn_end';

/** A chat tab the tab side put back, with its host as `chatHost.list` gave it. */
export function restoreHost(tabId: string, host: ChatHost): void {
  const seam = currentSeam();
  // The daemon runs its conversation: only what this window knew comes back from here.
  if (seam && host.engine === 'daemon') {
    restoreDaemonRecord(tabId, host, seam);
    return;
  }
  // Already watching it: the app never left.
  if (!seam || hasBridge(tabId)) return;
  const record = parseChatRecord(seam.recordOf(tabId));
  // Still in this window, as when another window had it or the connection dropped: the box,
  // the queue and the outbox it holds stand, and only the conversation comes from the log.
  const isHere = useChatStore.getState().chats[tabId] !== undefined;
  const bridge = host.bridge?.state.kind;
  const terminal = host.terminal?.state.kind;
  const isOtherApp = seam.appVersion !== undefined && host.appVersion !== seam.appVersion;
  if (host.state.kind === 'ended' || isOtherApp) {
    const endedBy = host.state.kind === 'ended' ? host.state.endedBy : 'daemon_restarted';
    endedHost(tabId, host, record, seam, endedBy, isHere);
    return;
  }
  if (terminal === 'exited' || terminal === 'failed') {
    endedHost(tabId, host, record, seam, 'exited', isHere);
    return;
  }
  if (bridge !== 'running' && bridge !== 'starting') {
    if (isHere) return;
    // Nothing to watch: a tab whose bridge never started starts it, one whose bridge ended
    // goes on as a plain terminal. Either way what was written goes back in the box.
    if (bridge !== undefined && terminal !== undefined) {
      useChatStore.getState().begin(tabId, record.launch?.mode ?? undefined);
      useChatStore.getState().fallBack(tabId, 'bridge_ended');
    }
    void putBackAll(tabId, host, record, seam);
    return;
  }
  rejoin(tabId, host, record, seam, isHere);
}

/** Its conversation stopped while the app was away: the tab carries on with a resume. */
function endedHost(
  tabId: string,
  host: ChatHost,
  record: ChatRecord,
  seam: HostSeam,
  endedBy: string,
  isHere: boolean,
): void {
  if (isEndedBy(endedBy)) noteHostEnded(tabId, endedBy);
  logChatTab(tabId, "a chat tab's conversation ended while the app was away", { endedBy });
  if (!isHere) void putBackAll(tabId, host, record, seam);
}

/** What was written and what waited, back in the box; what waited to go in, back in the outbox. */
async function putBackAll(
  tabId: string,
  host: ChatHost,
  record: ChatRecord,
  seam: HostSeam,
): Promise<void> {
  putBackDraft(tabId, record.draft);
  putBackOutbox(tabId, record.outbox);
  const waiting = await waitingFromRecord(tabId, host.id, seam.client, record.waiting, false);
  putBackInBox(tabId, waiting);
}

function rejoin(
  tabId: string,
  host: ChatHost,
  record: ChatRecord,
  seam: HostSeam,
  isHere: boolean,
): void {
  const launch: ChatLaunch = { ...(record.launch ?? NO_LAUNCH) };
  const { seenSeq } = record;
  let isTruncated = false;
  let isLive = false;
  let hasCrossed = false;
  /** Settles once the messages that waited are back in the list. */
  let restored: Promise<void> = Promise.resolve();
  const buffered: Replayed[] = [];
  const store = () => useChatStore.getState();

  /** From here on the lines are new to the app: what only the app knew goes back first. */
  const crossOver = () => {
    if (hasCrossed) return;
    hasCrossed = true;
    for (const card of record.cards) store().restoreCardChoice(tabId, card.id, card);
    if (record.rewind) store().setPendingRewind(tabId, record.rewind);
    // A turn that ended while the app was here was there to be seen.
    store().setHasUnseenEnd(tabId, false);
    for (const item of store().chats[tabId]?.items ?? []) {
      if (item.kind === 'request' && item.request === 'session' && item.state === 'pending') {
        restoreAsked(tabId, item.id, item.input);
      }
    }
  };
  const take = (link: ChatLink, entry: Replayed) => {
    const phase: LinePhase = entry.seq <= seenSeq ? 'seen' : 'missed';
    if (phase === 'missed') crossOver();
    link.handle(entry.message, phase);
  };

  const plan: Rejoin = {
    host: host.id,
    startsClaude: host.terminal === null,
    onReplay: (from) => {
      isTruncated = from > 1;
    },
    onLine: (message, seq, link) => {
      if (isLive) link.handle(message, 'live');
      else if (isTruncated) buffered.push({ message, seq });
      else take(link, { message, seq });
    },
    onLive: (link) => {
      isLive = true;
      if (isTruncated) takeTail(tabId, record, launch, buffered, link, take);
      crossOver();
      catchUp(tabId, record, link);
      void restored.then(() => deliverWhenReady(tabId));
    },
  };

  holdRecord(tabId);
  logChatTab(tabId, 'rejoining a held chat tab', { seenSeq, isHere });
  // What waits here goes on waiting: the chat starting over would hand it back to the box.
  const kept = isHere ? (store().chats[tabId]?.waiting ?? []) : [];
  if (kept.length > 0) store().updateWaiting(tabId, () => []);
  void rejoinChatBridge(
    tabId,
    { client: seam.client, instance: host.instance },
    host.cwd,
    launch,
    plan,
  );
  if (!isHere) {
    putBackDraft(tabId, record.draft);
    putBackOutbox(tabId, record.outbox);
  }
  const waiting = isHere
    ? Promise.resolve(kept)
    : waitingFromRecord(tabId, host.id, seam.client, record.waiting, true);
  restored = waiting.then((back) => {
    const chat = store().chats[tabId];
    if (!chat) return;
    if (chat.phase === 'unavailable') putBackInBox(tabId, back);
    else store().updateWaiting(tabId, (now) => [...back, ...now]);
    releaseRecord(tabId);
  });
}

/**
 * A log cut short: the past comes from the session's file, as a resume reads it, and only what
 * came after the last turn's end is taken from the log; the conversation says what is missing.
 */
function takeTail(
  tabId: string,
  record: ChatRecord,
  launch: ChatLaunch,
  buffered: readonly Replayed[],
  link: ChatLink,
  take: (link: ChatLink, entry: Replayed) => void,
): void {
  const store = useChatStore.getState();
  const lastEnd = buffered.findLastIndex(isTurnEnd);
  const tail = buffered.slice(lastEnd + 1);
  store.waitForPlugin(tabId, record.cli);
  store.activate(tabId, record.cli ?? '', null, launch.effort ?? null, record.session);
  store.setPickedModel(tabId, launch.model ?? null);
  const session = record.session ?? useTerminalStore.getState().tabs[tabId]?.resume ?? null;
  // The turn under way is in the file up to now, and comes again from the log: the log's goes.
  const isTurnUnderWay = tail.some(
    (entry) => entry.message.type === 'event' && entry.message.event.kind === 'user',
  );
  if (session) {
    store.expectHistory(tabId);
    const requestId = beginResumeRequest(tabId, session, (past) =>
      isTurnUnderWay ? upToLastPrompt(past) : past,
    );
    send(tabId, { type: 'read_session', requestId, id: session });
  }
  store.notify(tabId, 'replay_truncated', '');
  for (const entry of tail) take(link, entry);
  const end = buffered[lastEnd];
  if (end && end.seq > record.seenSeq && end.message.type === 'event') {
    const event = end.message.event;
    void historySettled(tabId).then(() => {
      // It ended while the app was away: a parent hears of it, and the tab shows it unseen.
      useChatStore.getState().setHasUnseenEnd(tabId, true);
      followSubSessionEvent(tabId, event);
    });
  }
}

function upToLastPrompt(past: readonly ChatItem[]): readonly ChatItem[] {
  const index = past.findLastIndex((item) => item.kind === 'user');
  return index < 0 ? past : past.slice(0, index);
}

function historySettled(tabId: string): Promise<void> {
  const isSettled = () => useChatStore.getState().chats[tabId]?.isLoadingHistory !== true;
  if (isSettled()) return Promise.resolve();
  return new Promise((resolve) => {
    const unsubscribe = useChatStore.subscribe(() => {
      if (!isSettled()) return;
      unsubscribe();
      resolve();
    });
  });
}

/** Live: what the view asks a session is asked again, and what was left unanswered is answered. */
function catchUp(tabId: string, record: ChatRecord, link: ChatLink): void {
  const chat = useChatStore.getState().chats[tabId];
  for (const request of link.takeOpenAppRequests()) {
    takeAppRequest(tabId, request.id, request.kind, request.input);
  }
  if (chat?.phase !== 'active') return;
  askSessionState(tabId);
  followHello(tabId, chat.baseRef);
  if (chat.sessionCwd) {
    const cwd: ChatEvent = { kind: 'cwd', cwd: chat.sessionCwd };
    followSession(tabId, cwd);
  }
  showChatPane(tabId, record.pane ?? chat.pane);
}

/**
 * What waited goes once the tab's `claude` is there to take it and the turn allows; the tab may
 * still be on its way back. A tab closed first takes it along.
 */
function deliverWhenReady(tabId: string): void {
  const isReady = () => useTerminalStore.getState().tabs[tabId]?.phase === 'ready';
  const isGone = () => !useChatStore.getState().chats[tabId];
  if (isGone()) return;
  if (isReady()) {
    void deliverWaiting(tabId);
    return;
  }
  const stops: (() => void)[] = [];
  const look = () => {
    if (!isGone() && !isReady()) return;
    for (const stop of stops) stop();
    if (!isGone()) void deliverWaiting(tabId);
  };
  stops.push(useTerminalStore.subscribe(look), useChatStore.subscribe(look));
}
