// A viewer of one conversation the daemon runs (`docs/daemon-chat/protocol.md`, 事件與快照): a
// snapshot, then the numbered events in order. It never does I/O: what it needs from the daemon
// comes back as actions (open again after the last `seq` held, load older items), which the
// caller carries out and answers with the next input. Nothing here throws, whatever it is given.
import type {
  ChatControls,
  ChatDesktop,
  ChatOpened,
  ChatRef,
  ChatStatus,
  ChatWatchEvent,
} from '@/gen/proto';
import { isRecord } from '../wireValues';
import {
  count,
  isSameChat,
  list,
  millis,
  readChatRef,
  readControls,
  readQueue,
  readStatus,
  str,
} from './decode';
import { readItem } from './decodeItem';
import { applyBody } from './viewerEvents';
import { entriesOf, firstTitle, joinOlder, NO_TITLE, titleOf, trimEntries } from './viewerItems';
import type { ChatViewer, ViewerAction, ViewerInput, ViewerStep } from './viewerTypes';

export type { ChatViewer, ViewerAction, ViewerEnd, ViewerInput, ViewerStep } from './viewerTypes';

const IDLE: ChatStatus = { state: 'idle', isLive: true, turnTokens: 0 };
const NO_CONTROLS: ChatControls = { modes: [], models: [], efforts: [] };

/** A viewer of `chat` before anything came: open it afresh. */
export function createViewer(chat: ChatRef): ChatViewer {
  return {
    chat,
    epoch: null,
    next: 0,
    title: '',
    cwd: '',
    status: IDLE,
    controls: NO_CONTROLS,
    queue: [],
    entries: [],
    earlier: null,
    loadingEarlier: null,
    isEarlierFailed: false,
    isReopening: false,
    end: null,
    following: null,
    desktop: null,
    modeBeforePlan: null,
    hasUnseenEnd: false,
    said: NO_TITLE,
    skipped: 0,
  };
}

/** What `chat.watch` asks for: the events after the last one held, or a snapshot. */
export function openRequest(viewer: ChatViewer): { epoch: string | null; after: number | null } {
  return viewer.epoch === null ? { epoch: null, after: null } : reopenAfter(viewer);
}

function reopenAfter(viewer: ChatViewer) {
  return { epoch: viewer.epoch, after: Math.max(0, viewer.next - 1) };
}

const step = (viewer: ChatViewer, ...actions: ViewerAction[]): ViewerStep => ({ viewer, actions });

function reopen(viewer: ChatViewer, isAfresh: boolean): ViewerStep {
  if (viewer.isReopening) return step(viewer);
  const at = isAfresh ? { epoch: null, after: null } : reopenAfter(viewer);
  return step({ ...viewer, isReopening: true }, { kind: 'reopen', ...at });
}

function skip(viewer: ChatViewer): ViewerStep {
  return step({ ...viewer, skipped: viewer.skipped + 1 });
}

/** The events of a page or a batch, in order, up to a gap; `next` is the sender's own. */
function applyEvents(viewer: ChatViewer, events: unknown, next: number | undefined): ViewerStep {
  let current = viewer;
  const actions: ViewerAction[] = [];
  let isGap = false;
  for (const raw of Array.isArray(events) ? events : []) {
    const seq = isRecord(raw) ? count(raw.seq) : undefined;
    if (seq === undefined || seq === 0) {
      current = { ...current, skipped: current.skipped + 1 };
      continue;
    }
    if (seq < current.next) continue;
    if (seq > current.next) {
      isGap = true;
      break;
    }
    const applied = applyBody(
      { ...current, next: seq + 1 },
      (raw as Record<string, unknown>).body,
      seq,
      millis((raw as Record<string, unknown>).at),
    );
    current = applied.isRead
      ? applied.viewer
      : { ...applied.viewer, skipped: applied.viewer.skipped + 1 };
    if (applied.action) actions.push(applied.action);
  }
  if (isGap || (next !== undefined && next > current.next)) {
    const reopened = reopen(current, false);
    return step(reopened.viewer, ...actions, ...reopened.actions);
  }
  return step(current, ...actions);
}

function applySnapshot(viewer: ChatViewer, raw: Record<string, unknown>): ViewerStep {
  const chat = readChatRef(raw.chat);
  const epoch = str(raw.epoch);
  const next = count(raw.next);
  const status = readStatus(raw.status);
  const controls = readControls(raw.controls);
  if (!chat || !epoch || next === undefined || !status || !controls) return skip(viewer);
  const isSame = isSameChat(chat, viewer.chat);
  const isSuccessor = isSameChat(chat, viewer.following);
  // A snapshot of another conversation is a late answer for one this viewer no longer shows.
  if (!isSame && !isSuccessor) return step(viewer);
  const asOf = Math.max(0, next - 1);
  const held = new Map(viewer.entries.map((entry) => [entry.item.id, entry]));
  const items = list(raw.items, readItem) ?? [];
  const entries = trimEntries(
    entriesOf(items, (item) => ({
      item,
      asOf,
      endedAt: isSame ? (held.get(item.id)?.endedAt ?? null) : null,
      place: item.order,
    })),
  );
  const said = isSame && viewer.said.title !== null ? viewer.said : titleOf(items);
  const isNewTurn =
    status.turnStartedAt !== undefined && status.turnStartedAt !== viewer.status.turnStartedAt;
  const fresh: ChatViewer = {
    ...viewer,
    chat,
    epoch,
    next,
    title: str(raw.title) ?? '',
    cwd: str(raw.cwd) ?? '',
    status,
    controls,
    queue: readQueue(raw.queue) ?? [],
    entries: entries.entries,
    earlier: entries.isDropped ? null : (str(raw.earlier) ?? null),
    loadingEarlier: null,
    isEarlierFailed: false,
    isReopening: false,
    end: null,
    following: null,
    desktop: isSame ? viewer.desktop : null,
    hasUnseenEnd: viewer.hasUnseenEnd && !isNewTurn,
    said,
  };
  return withPast(fresh);
}

/**
 * A snapshot with none of the person's messages yet, of a conversation that has a past: one
 * taken up again (`--resume`), forked or rebuilt starts so, its past only in the record. The
 * latest page of it comes at once, as the app's own engine shows the past when it takes one up.
 */
function withPast(viewer: ChatViewer): ViewerStep {
  const hasSaid = viewer.entries.some((entry) => entry.item.body.kind === 'user');
  return hasSaid ? step(viewer) : requestEarlier(viewer);
}

function applyOpened(viewer: ChatViewer, opened: unknown): ViewerStep {
  if (!isRecord(opened)) return skip(viewer);
  if (opened.kind === 'snapshot') return applySnapshot(viewer, opened);
  if (opened.kind !== 'events' || viewer.epoch === null) return skip(viewer);
  const applied = applyEvents({ ...viewer, isReopening: false }, opened.events, count(opened.next));
  if (opened.hasLater !== true || applied.viewer.isReopening) return applied;
  const more = reopen(applied.viewer, false);
  return step(more.viewer, ...applied.actions, ...more.actions);
}

function applyBatch(viewer: ChatViewer, batch: unknown): ViewerStep {
  if (!isRecord(batch) || viewer.epoch === null) return skip(viewer);
  if (!isSameChat(readChatRef(batch.chat), viewer.chat)) return step(viewer);
  if (batch.epoch !== viewer.epoch) return reopen(viewer, true);
  // An empty batch with a later `next` was too large to send: it is fetched with `after`.
  return applyEvents(viewer, batch.events, count(batch.next));
}

function applyEarlier(viewer: ChatViewer, cursor: string, page: unknown): ViewerStep {
  if (cursor !== viewer.loadingEarlier || !isRecord(page)) return step(viewer);
  const items = list(page.items, readItem) ?? [];
  const joined = joinOlder(viewer.entries, items, Math.max(0, viewer.next - 1));
  return step({
    ...viewer,
    entries: joined.entries,
    earlier: joined.isCut ? null : (str(page.earlier) ?? null),
    loadingEarlier: null,
    isEarlierFailed: false,
    said: { ...viewer.said, title: firstTitle(items) ?? viewer.said.title },
  });
}

export function applyViewerInput(viewer: ChatViewer, input: ViewerInput): ViewerStep {
  switch (input.kind) {
    case 'opened':
      return applyOpened(viewer, input.opened);
    case 'events':
      return applyBatch(viewer, input.batch);
    case 'desktop':
      return isRecord(input.desktop) && isSameChat(readChatRef(input.desktop.chat), viewer.chat)
        ? step({ ...viewer, desktop: input.desktop })
        : step(viewer);
    case 'lagged':
      return viewer.epoch === null ? step(viewer) : reopen(viewer, false);
    case 'followed': {
      const chat = readChatRef(input.chat);
      return chat ? step({ ...viewer, following: chat }, { kind: 'followed', chat }) : skip(viewer);
    }
    case 'earlier':
      return applyEarlier(viewer, input.cursor, input.page);
    case 'earlierFailed':
      return input.cursor === viewer.loadingEarlier
        ? step({ ...viewer, loadingEarlier: null, isEarlierFailed: true })
        : step(viewer);
    case 'reopenFailed':
      return viewer.isReopening ? step({ ...viewer, isReopening: false }) : step(viewer);
    case 'seen':
      return viewer.hasUnseenEnd ? step({ ...viewer, hasUnseenEnd: false }) : step(viewer);
    default:
      return skip(viewer);
  }
}

/** Older items, when there are and none are on their way: as the person scrolls up to them. */
export function requestEarlier(viewer: ChatViewer): ViewerStep {
  if (viewer.earlier === null || viewer.loadingEarlier !== null) return step(viewer);
  const cursor = viewer.earlier;
  return step(
    { ...viewer, loadingEarlier: cursor, isEarlierFailed: false },
    { kind: 'loadEarlier', cursor },
  );
}

/** A frame of the desktop's `chat.watch` stream as the viewer's input; null for the others. */
export function watchInput(frame: ChatWatchEvent): ViewerInput | null {
  const raw: unknown = frame;
  if (!isRecord(raw)) return null;
  if ('opened' in raw) return { kind: 'opened', opened: raw.opened as ChatOpened };
  if ('events' in raw) return { kind: 'events', batch: raw.events };
  if ('desktop' in raw) return { kind: 'desktop', desktop: raw.desktop as ChatDesktop };
  if (isRecord(raw.followed)) return { kind: 'followed', chat: raw.followed.chat as ChatRef };
  if (isRecord(raw.lagged)) return { kind: 'lagged', next: count(raw.lagged.next) ?? 0 };
  return null;
}
