// Writes the chat part of each held tab's record through the seam: what is typed once typing
// stops (the tab side waits about a second more), and at once what must survive quitting right
// after it: a send, a message queued or handed over, a card answered, a rewind half done, a
// report waiting to go. Before quitting, `flushChatRecords` writes every tab at once.
import { launchOf, seenSeqOf } from '../bridgeSession';
import type { ChatItem, ChatState, QueuedPrompt } from '../chatModel';
import { useChatStore } from '../chatStore';
import { readDraft, useDraftStore } from '../draft/draftStore';
import type { HostSeam } from '../hostSeam';
import { outboxOf } from '../subSession/courier';
import { excerptOf } from '../subSession/subSessionModel';
import { daemonRecordOf } from '../viewer/daemonRecord';
import {
  boundChatRecord,
  type CardRecord,
  CHAT_RECORD_VERSION,
  type ChatRecord,
  cardRecord,
  type ParcelRecord,
  rewindRecord,
  type WaitingRecord,
} from './chatRecord';
import { dropUnheld, forgetImages, hostImageOf, keepImages } from './hostImages';
import { putBackSettled } from './putBack';
import { onRecordChange } from './recordSignals';

/** Changes close together go as one write; the tab side waits about a second more. */
const COALESCE_MS = 250;

interface Sync {
  seam: HostSeam;
  timers: Map<string, number>;
  /** What each tab's record was last written as. */
  written: Map<string, string>;
  /** Tabs being put back: what they hold is not all there yet. */
  held: Set<string>;
}

let sync: Sync | null = null;

function cardsOf(items: readonly ChatItem[]): CardRecord[] {
  return items.flatMap((item) => {
    if (item.kind !== 'request' || item.state === 'pending') return [];
    const card = cardRecord({
      id: item.id,
      ...(item.planMode ? { planMode: item.planMode } : {}),
      ...(item.summary ? { summary: item.summary } : {}),
    });
    return card ? [card] : [];
  });
}

function waitingOf(tabId: string, waiting: readonly QueuedPrompt[]): WaitingRecord[] {
  return waiting.map((entry) => {
    const images = entry.images.map((image) => hostImageOf(tabId, image.id));
    const kept = images.filter((image): image is string => image !== null && image !== 'lost');
    return {
      id: entry.id,
      text: entry.text,
      images: kept,
      state: entry.state,
      ...(kept.length < entry.images.length ? { isMissingImages: true as const } : {}),
    };
  });
}

function parcelsOf(tabId: string): ParcelRecord[] {
  return outboxOf(tabId).flatMap((parcel): ParcelRecord[] => {
    if (parcel.kind === 'message') return [{ kind: 'message', text: parcel.text }];
    if (parcel.kind !== 'report') return [];
    // The parent reads only this much of the reply: what is kept says the same.
    return [
      { kind: 'report', report: { ...parcel.report, reply: excerptOf(parcel.report.reply) } },
    ];
  });
}

/** The chat part of the tab's record as things stand now. */
export function chatRecordOf(tabId: string, chat: ChatState): ChatRecord {
  return boundChatRecord({
    v: CHAT_RECORD_VERSION,
    seenSeq: seenSeqOf(tabId),
    launch: launchOf(tabId),
    cli: chat.cli,
    session: chat.sessionId,
    pane: chat.phase === 'active' ? chat.pane : null,
    draft: readDraft(tabId).text,
    waiting: waitingOf(tabId, chat.waiting),
    cards: cardsOf(chat.items),
    rewind: rewindRecord(chat.pendingRewind),
    outbox: parcelsOf(tabId),
  });
}

function write(tabId: string, isImmediate: boolean): void {
  if (!sync) return;
  const { seam, held, timers } = sync;
  window.clearTimeout(timers.get(tabId));
  timers.delete(tabId);
  const chat = useChatStore.getState().chats[tabId];
  const host = seam.hostOf(tabId);
  if (!chat || host === null || held.has(tabId)) return;
  if (useChatStore.getState().viewers[tabId]) {
    // The daemon keeps the queue and the cards: version 2 keeps only what this window shows.
    dropUnheld(tabId, seam.client, new Set());
    const record = daemonRecordOf(tabId, chat);
    // Its queue changing changes nothing here: only a record that differs is written.
    if (JSON.stringify(record) !== sync.written.get(tabId)) send(tabId, record, isImmediate);
    return;
  }
  const pictures = chat.waiting.flatMap((entry) => entry.images);
  void keepImages(tabId, host, seam.client, pictures, () => schedule(tabId, true));
  dropUnheld(tabId, seam.client, new Set(pictures.map((image) => image.id)));
  send(tabId, chatRecordOf(tabId, chat), isImmediate);
}

function send(tabId: string, record: unknown, isImmediate: boolean): void {
  if (!sync) return;
  const text = JSON.stringify(record);
  if (text === sync.written.get(tabId) && !isImmediate) return;
  sync.written.set(tabId, text);
  sync.seam.patchRecord(tabId, record, isImmediate ? { immediate: true } : undefined);
}

function schedule(tabId: string, isImmediate: boolean): void {
  if (!sync) return;
  if (isImmediate) {
    write(tabId, true);
    return;
  }
  if (sync.timers.has(tabId)) return;
  sync.timers.set(
    tabId,
    window.setTimeout(() => write(tabId, false), COALESCE_MS),
  );
}

/** What in a chat the record keeps changed, and how soon it must be written. */
function changeOf(chat: ChatState, was: ChatState | undefined): 'none' | 'soon' | 'now' {
  if (!was) return 'soon';
  if (chat.waiting !== was.waiting || chat.pendingRewind !== was.pendingRewind) return 'now';
  return chat.items !== was.items ||
    chat.pane !== was.pane ||
    chat.sessionId !== was.sessionId ||
    chat.cli !== was.cli
    ? 'soon'
    : 'none';
}

/** Starts writing records through `seam`; returns what stops it. */
export function startRecordSync(seam: HostSeam): () => void {
  stopRecordSync();
  const own: Sync = { seam, timers: new Map(), written: new Map(), held: new Set() };
  sync = own;
  const stops = [
    onRecordChange((tabId, isImmediate) => schedule(tabId, isImmediate)),
    useChatStore.subscribe((state, previous) => {
      for (const [tabId, chat] of Object.entries(state.chats)) {
        const was = previous.chats[tabId];
        if (chat === was) continue;
        const change = changeOf(chat, was);
        if (change !== 'none') schedule(tabId, change === 'now');
      }
      for (const tabId of Object.keys(previous.chats)) {
        if (!state.chats[tabId]) forgetTab(tabId);
      }
    }),
    useDraftStore.subscribe((state, previous) => {
      const tabIds = new Set([...Object.keys(state.drafts), ...Object.keys(previous.drafts)]);
      for (const tabId of tabIds) {
        if (state.drafts[tabId]?.text !== previous.drafts[tabId]?.text) schedule(tabId, false);
      }
    }),
  ];
  return () => {
    for (const stop of stops) stop();
    for (const timer of own.timers.values()) window.clearTimeout(timer);
    if (sync === own) sync = null;
  };
}

function stopRecordSync(): void {
  if (!sync) return;
  for (const timer of sync.timers.values()) window.clearTimeout(timer);
  sync = null;
}

function forgetTab(tabId: string): void {
  if (!sync) return;
  window.clearTimeout(sync.timers.get(tabId));
  sync.timers.delete(tabId);
  sync.written.delete(tabId);
  sync.held.delete(tabId);
  forgetImages(tabId);
}

/** Writes nothing for the tab until `releaseRecord`: it is being put back. */
export function holdRecord(tabId: string): void {
  sync?.held.add(tabId);
}

export function releaseRecord(tabId: string): void {
  if (!sync?.held.delete(tabId)) return;
  schedule(tabId, true);
}

/** Before quitting: every held tab's record, written now. */
export function flushChatRecords(): void {
  for (const tabId of Object.keys(useChatStore.getState().chats)) write(tabId, true);
}

/**
 * The tab moved to host `next`, and the one it left ends once this settles: what came back from
 * the old host is here first, the waiting messages' pictures go up to the new one, and the record
 * names them there.
 */
export async function handOverHost(tabId: string, next: string): Promise<void> {
  await putBackSettled(tabId);
  const own = sync;
  const chat = useChatStore.getState().chats[tabId];
  if (!own || !chat) return;
  const pictures = chat.waiting.flatMap((entry) => entry.images);
  await keepImages(tabId, next, own.seam.client, pictures, () => {});
  write(tabId, true);
}
