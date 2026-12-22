// What one numbered event does to what a viewer holds (`protocol.md`, 事件與快照). Items are
// replaced whole by id; a streamed piece applies only past the `seq` its item is as of.
import type { ChatItem, PermissionModeId } from '@/gen/proto';
import { isRecord } from '../wireValues';
import { readChatRef, readControls, readEndReason, readQueue, readStatus, str } from './decode';
import { readItem } from './decodeItem';
import { cutUtf8, MAX_ASSISTANT_ITEM_BYTES, MAX_THINKING_ITEM_BYTES } from './limits';
import { hearMessage, indexOfItem, putEntry, trimEntries, type ViewerEntry } from './viewerItems';
import type { ChatViewer, ViewerAction } from './viewerTypes';

export interface Applied {
  viewer: ChatViewer;
  action: ViewerAction | null;
  /** False for an event of a kind or shape this viewer cannot read. */
  isRead: boolean;
}

const read = (viewer: ChatViewer, action: ViewerAction | null = null): Applied => ({
  viewer,
  action,
  isRead: true,
});
const UNREAD = (viewer: ChatViewer): Applied => ({ viewer, action: null, isRead: false });

function textOf(item: ChatItem | undefined): string | null {
  const body = item?.body;
  return body?.kind === 'assistant' || body?.kind === 'thinking' ? body.text : null;
}

/** When the item's content ended, as far as the events tell. */
function endedAt(item: ChatItem, was: ViewerEntry | undefined, at: number | null): number | null {
  const before = was?.item.body;
  if (item.body.kind === 'tool') {
    // A call that came back has its output; one a turn's end settled has none and no end time.
    const isBack = item.body.state !== 'running' && item.body.output !== undefined;
    const wasRunning = before?.kind === 'tool' && before.state === 'running';
    return isBack && wasRunning ? at : (was?.endedAt ?? null);
  }
  if (item.body.kind === 'thinking') {
    const grew = (textOf(was?.item)?.length ?? -1) < item.body.text.length;
    return grew ? at : (was?.endedAt ?? null);
  }
  return was?.endedAt ?? null;
}

function putItem(viewer: ChatViewer, raw: unknown, seq: number, at: number | null): Applied {
  const item = readItem(raw);
  if (!item) return UNREAD(viewer);
  const index = indexOfItem(viewer.entries, item.id);
  const was = viewer.entries[index];
  const oldest = viewer.entries[0];
  // One older than all held belongs to what `earlier` has yet to bring, as it now stands.
  if (!was && oldest && viewer.earlier !== null && item.order < oldest.place) {
    return read(viewer);
  }
  const entry: ViewerEntry = {
    item,
    asOf: seq,
    endedAt: endedAt(item, was, at),
    place: was?.place ?? item.order,
  };
  const trimmed = trimEntries(putEntry(viewer.entries, entry));
  return read({
    ...viewer,
    entries: trimmed.entries,
    earlier: trimmed.isDropped ? null : viewer.earlier,
    isCut: viewer.isCut || trimmed.isDropped,
    pastProblem: trimmed.isDropped ? null : viewer.pastProblem,
    said:
      !was && item.body.kind === 'user' ? hearMessage(viewer.said, item.body.text) : viewer.said,
    hasUnseenEnd: viewer.hasUnseenEnd || (!was && item.body.kind === 'turnEnd'),
  });
}

function appendText(
  viewer: ChatViewer,
  raw: Record<string, unknown>,
  seq: number,
  at: number | null,
) {
  const id = str(raw.id);
  const piece = str(raw.text);
  if (id === undefined || piece === undefined) return UNREAD(viewer);
  const index = indexOfItem(viewer.entries, id);
  const entry = viewer.entries[index];
  const body = entry?.item.body;
  if (!entry || seq <= entry.asOf || (body?.kind !== 'assistant' && body?.kind !== 'thinking')) {
    return read(viewer);
  }
  const limit = body.kind === 'assistant' ? MAX_ASSISTANT_ITEM_BYTES : MAX_THINKING_ITEM_BYTES;
  const next: ViewerEntry = {
    ...entry,
    item: { ...entry.item, body: { ...body, text: cutUtf8(body.text + piece, limit) } },
    asOf: seq,
    endedAt: body.kind === 'thinking' ? at : entry.endedAt,
  };
  const entries = [...viewer.entries];
  entries[index] = next;
  return read({ ...viewer, entries });
}

function modeBeforePlan(was: PermissionModeId | undefined, now: PermissionModeId | undefined) {
  return now === 'plan' && was !== undefined && was !== 'plan' && was !== 'unknown' ? was : null;
}

export function applyBody(
  viewer: ChatViewer,
  raw: unknown,
  seq: number,
  at: number | null,
): Applied {
  if (!isRecord(raw)) return UNREAD(viewer);
  switch (raw.kind) {
    case 'itemAdded':
    case 'itemChanged':
      return putItem(viewer, raw.item, seq, at);
    case 'textAppended':
      return appendText(viewer, raw, seq, at);
    case 'statusChanged': {
      const status = readStatus(raw.status);
      if (!status) return UNREAD(viewer);
      const isNewTurn =
        status.turnStartedAt !== undefined && status.turnStartedAt !== viewer.status.turnStartedAt;
      return read({ ...viewer, status, hasUnseenEnd: viewer.hasUnseenEnd && !isNewTurn });
    }
    case 'controlsChanged': {
      const controls = readControls(raw.controls);
      if (!controls) return UNREAD(viewer);
      const before = modeBeforePlan(viewer.controls.mode, controls.mode);
      return read({ ...viewer, controls, modeBeforePlan: before ?? viewer.modeBeforePlan });
    }
    case 'queueChanged': {
      const queue = readQueue(raw.queue);
      return queue ? read({ ...viewer, queue }) : UNREAD(viewer);
    }
    case 'cleared': {
      const next = readChatRef(raw.next);
      if (!next) return UNREAD(viewer);
      return read({ ...viewer, end: { kind: 'cleared', next } }, { kind: 'cleared', next });
    }
    case 'ended': {
      const reason = readEndReason(raw.reason);
      return read({ ...viewer, end: { kind: 'ended', reason } }, { kind: 'ended', reason });
    }
    default:
      return UNREAD(viewer);
  }
}
