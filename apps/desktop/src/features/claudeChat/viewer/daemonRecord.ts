// The chat part of a held tab's record when the daemon's engine runs it (`stage2.md`, 第 1 階段的
// record): version 2, only what this window shows. The daemon keeps the queue, the cards and what
// was seen; a version 1 record's waiting messages go to it (`daemonHandover.ts`).
import type { ChatPane } from '../chatModel';
import { readDraft } from '../draft/draftStore';
import {
  boundChatRecord,
  type CardRecord,
  EMPTY_CHAT_RECORD,
  type ParcelRecord,
  parseChatRecord,
  rewindRecord,
  type WaitingRecord,
} from '../hosting/chatRecord';
import type { RewindPoint } from '../rewind/rewindActions';
import { outboxOf } from '../subSession/courier';
import { excerptOf } from '../subSession/subSessionModel';
import { isRecord } from '../wireValues';

export const DAEMON_RECORD_VERSION = 2;

export interface DaemonChatRecord {
  v: typeof DAEMON_RECORD_VERSION;
  pane: ChatPane | null;
  draft: string;
  /** Choices on cards that only this window knew; none so far on this engine. */
  cards: CardRecord[];
  rewind: RewindPoint | null;
  outbox: ParcelRecord[];
}

/** What a record of either version says, bounded as version 1 is. */
export interface ReadRecord {
  record: DaemonChatRecord;
  /** A version 1 record's waiting messages, for the daemon to take. */
  waiting: WaitingRecord[];
}

function fromChecked(checked: ReturnType<typeof parseChatRecord>): DaemonChatRecord {
  return {
    v: DAEMON_RECORD_VERSION,
    pane: checked.pane,
    draft: checked.draft,
    cards: checked.cards,
    rewind: checked.rewind,
    outbox: checked.outbox,
  };
}

/** The chat part as another launch left it, of either version; anything unreadable is not there. */
export function readDaemonRecord(raw: unknown): ReadRecord {
  if (isRecord(raw) && raw.v === DAEMON_RECORD_VERSION) {
    // Version 1's checks and bounds, on the fields both versions have.
    const checked = parseChatRecord({ ...raw, v: 1, waiting: [] });
    return { record: fromChecked(checked), waiting: [] };
  }
  const checked = parseChatRecord(raw);
  return { record: fromChecked(checked), waiting: checked.waiting };
}

function parcelsOf(tabId: string): ParcelRecord[] {
  return outboxOf(tabId).flatMap((parcel): ParcelRecord[] => {
    if (parcel.kind === 'message') return [{ kind: 'message', text: parcel.text }];
    if (parcel.kind !== 'report') return [];
    return [
      { kind: 'report', report: { ...parcel.report, reply: excerptOf(parcel.report.reply) } },
    ];
  });
}

/** The chat part of the tab's record as things stand now, within version 1's bounds. */
export function daemonRecordOf(
  tabId: string,
  chat: { phase: string; pane: ChatPane; pendingRewind: RewindPoint | null },
): DaemonChatRecord {
  const bounded = boundChatRecord({
    ...EMPTY_CHAT_RECORD,
    pane: chat.phase === 'active' ? chat.pane : null,
    draft: readDraft(tabId).text,
    rewind: rewindRecord(chat.pendingRewind),
    outbox: parcelsOf(tabId),
  });
  return fromChecked(bounded);
}
