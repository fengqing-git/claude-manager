// The `chat.watch` of a tab on the daemon's engine, for as long as the tab shows the conversation:
// what the stream brings goes to the viewer, and what the viewer asks for is done here (open again
// after the last event held, load older items). A stream that ends is opened again once it can
// be; a conversation the daemon can no longer run leaves the tab to its terminal. What Claude
// asks the app itself (`appRequest`) is the daemon's to answer now: it goes unheard here.
import type { ApiError, ChatDesktop, ChatOpened } from '@/ipc/types';
import { logChatTab } from '../sessionLog';
import { followStarts } from '../subSession/subSessionAdopt';
import { openRequest, requestEarlier, type ViewerAction, type ViewerInput } from './chatViewer';
import { fillContent } from './daemonContent';
import { followAdded, followDesktop, followOpened, itemsAddedIn } from './daemonFollow';
import { type DaemonLink, followLink, linkOf } from './daemonLink';
import { changeDaemonChat, daemonChatOf, feedViewer } from './daemonStore';
import { endedByEngine } from './engineFailure';

/** Watches opened in a row that never delivered: then the tab gives up on the engine. */
const MAX_RETRIES = 5;
const RETRY_MS = 2000;

const tokens = new WeakMap<DaemonLink, object>();

/** Opens the tab's watch: after the last event held, or for a snapshot. */
export function watchChat(tabId: string, at?: { epoch: string | null; after: number | null }) {
  const link = linkOf(tabId);
  const state = daemonChatOf(tabId);
  if (!link || !state) return;
  link.watch?.close();
  link.watch = null;
  const token = {};
  tokens.set(link, token);
  const isCurrent = () => linkOf(tabId) === link && tokens.get(link) === token;
  const { epoch, after } = at ?? openRequest(state.viewer);
  const params = {
    chat: link.chat,
    ...(epoch !== null ? { epoch } : {}),
    ...(after !== null ? { after } : {}),
    place: 'tab' as const,
  };
  link.watch = link.calls.watch(params, {
    onWatching: (viewer) => {
      if (isCurrent()) link.viewer = viewer;
    },
    onOpened: (opened: ChatOpened) => {
      if (!isCurrent()) return;
      link.retries = 0;
      const isSnapshot = opened.kind === 'snapshot';
      const before = daemonChatOf(tabId)?.viewer.next ?? 0;
      take(tabId, { kind: 'opened', opened });
      if (isSnapshot) followOpened(tabId);
      else followAdded(tabId, itemsAddedIn(opened, before, nextOf(tabId)));
      followStarts(tabId);
    },
    onEvents: (batch) => {
      if (!isCurrent()) return;
      link.retries = 0;
      const before = daemonChatOf(tabId)?.viewer.next ?? 0;
      take(tabId, { kind: 'events', batch });
      followAdded(tabId, itemsAddedIn(batch, before, nextOf(tabId)));
      followStarts(tabId);
    },
    onDesktop: (desktop: ChatDesktop) => {
      if (!isCurrent()) return;
      const was = daemonChatOf(tabId)?.viewer.desktop ?? null;
      take(tabId, { kind: 'desktop', desktop });
      followDesktop(tabId, was, desktop);
    },
    onFollowed: ({ chat }) => {
      if (!isCurrent()) return;
      followLink(link, chat);
      take(tabId, { kind: 'followed', chat });
    },
    onEnd: (error) => {
      if (!isCurrent()) return;
      link.watch = null;
      onEnd(tabId, link, error);
    },
  });
}

const nextOf = (tabId: string) => daemonChatOf(tabId)?.viewer.next ?? 0;

function take(tabId: string, input: ViewerInput): void {
  for (const action of feedViewer(tabId, input)) carryOut(tabId, action);
  fillContent(tabId);
}

function carryOut(tabId: string, action: ViewerAction): void {
  switch (action.kind) {
    case 'reopen':
      watchChat(tabId, { epoch: action.epoch, after: action.after });
      return;
    case 'loadEarlier':
      void loadEarlier(tabId, action.cursor);
      return;
    case 'ended':
      endedByEngine(tabId, action.reason);
      return;
    case 'followed': {
      const link = linkOf(tabId);
      if (link) followLink(link, action.chat);
      return;
    }
    default:
      // `cleared`: the stream follows the conversation that goes on, and says so.
      return;
  }
}

async function loadEarlier(tabId: string, cursor: string): Promise<void> {
  const link = linkOf(tabId);
  if (!link) return;
  try {
    const page = await link.calls.items({ chat: link.chat, cursor });
    if (linkOf(tabId) === link) take(tabId, { kind: 'earlier', cursor, page });
  } catch {
    if (linkOf(tabId) === link) take(tabId, { kind: 'earlierFailed', cursor });
  }
}

/** The person scrolled up to the oldest item held: older ones come, if there are. */
export function showEarlier(tabId: string): void {
  let actions: readonly ViewerAction[] = [];
  changeDaemonChat(tabId, (state) => {
    const step = requestEarlier(state.viewer);
    actions = step.actions;
    return step.viewer === state.viewer ? state : { ...state, viewer: step.viewer };
  });
  for (const action of actions) carryOut(tabId, action);
}

/** Watches again once the connection is back. */
function whenConnected(tabId: string, link: DaemonLink): void {
  if (link.client.connectionState() === 'connected') {
    later(tabId, link);
    return;
  }
  link.stopWaiting?.();
  const stop = link.client.onConnectionChange((state) => {
    if (state !== 'connected') return;
    stop();
    link.stopWaiting = null;
    if (linkOf(tabId) === link && link.watch === null) watchChat(tabId);
  });
  link.stopWaiting = stop;
}

function later(tabId: string, link: DaemonLink): void {
  link.retries += 1;
  if (link.retries > MAX_RETRIES) {
    endedByEngine(tabId, 'failed');
    return;
  }
  setTimeout(() => {
    if (linkOf(tabId) === link && link.watch === null) watchChat(tabId);
  }, RETRY_MS);
}

function onEnd(tabId: string, link: DaemonLink, error: ApiError): void {
  logChatTab(tabId, "a chat tab's watch ended", { code: error.code });
  switch (error.code) {
    case 'disconnected':
      whenConnected(tabId, link);
      return;
    case 'busy':
      later(tabId, link);
      return;
    case 'invalid_request':
      endedByEngine(tabId, error.params?.reason === 'unsupported' ? 'unsupported' : 'failed');
      return;
    case 'not_found':
    case 'instance_not_running':
      // The conversation's programs are gone: the tab says so as its host does.
      endedByEngine(tabId, 'exited');
      return;
    default:
      endedByEngine(tabId, 'failed');
  }
}
