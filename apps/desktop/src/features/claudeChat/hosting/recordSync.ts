// Writes the chat part of each held tab's record through the seam: what is typed once typing
// stops (the tab side waits about a second more), and at once what must survive quitting right
// after it: a send, a rewind half done. The box coming to hold words, pictures or files, or none
// again, goes at once too: the daemon holds a sub-session's report back while it holds any.
// Before quitting, `flushChatRecords` writes every tab at once.
import type { ChatState } from '../chatModel';
import { useChatStore } from '../chatStore';
import { type ComposerDraft, useDraftStore } from '../draft/draftStore';
import type { HostSeam } from '../hostSeam';
import { daemonRecordOf, hasAttachments } from '../viewer/daemonRecord';
import { dropUnheld, forgetImages } from './hostImages';
import { putBackSettled } from './putBack';
import { onRecordChange } from './recordSignals';

/** Changes close together go as one write; the tab side waits about a second more. */
const COALESCE_MS = 250;

interface Sync {
  seam: HostSeam;
  timers: Map<string, number>;
  /** What each tab's record was last written as. */
  written: Map<string, string>;
}

let sync: Sync | null = null;

function write(tabId: string, isImmediate: boolean): void {
  if (!sync) return;
  const { seam, timers } = sync;
  window.clearTimeout(timers.get(tabId));
  timers.delete(tabId);
  const chat = useChatStore.getState().chats[tabId];
  const host = seam.hostOf(tabId);
  if (!chat || host === null) return;
  // The daemon keeps the queue and the cards: version 2 keeps only what this window shows.
  dropUnheld(tabId, seam.client, new Set());
  const record = daemonRecordOf(tabId, chat);
  // Its queue changing changes nothing here: only a record that differs is written.
  if (JSON.stringify(record) !== sync.written.get(tabId)) send(tabId, record, isImmediate);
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

/**
 * Whether the box holds anything, however the daemon reads the record's draft (spaces counted or
 * not): words, pictures or files.
 */
function fillOf(draft: ComposerDraft | undefined): string {
  const text = draft?.text ?? '';
  const isAttached = hasAttachments(draft);
  return `${isAttached || text !== ''}/${isAttached || text.trim() !== ''}`;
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
  const own: Sync = { seam, timers: new Map(), written: new Map() };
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
        const draft = state.drafts[tabId];
        const was = previous.drafts[tabId];
        const isFillChanged = fillOf(draft) !== fillOf(was);
        const isKeptChanged =
          (draft?.text ?? '') !== (was?.text ?? '') ||
          hasAttachments(draft) !== hasAttachments(was);
        if (isFillChanged || isKeptChanged) schedule(tabId, isFillChanged);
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
  forgetImages(tabId);
}

/** Before quitting: every held tab's record, written now. */
export function flushChatRecords(): void {
  for (const tabId of Object.keys(useChatStore.getState().chats)) write(tabId, true);
}

/**
 * The tab moved to host `next`, and the one it left ends once this settles: what came back from
 * the old host is here first, and the record is written to the new one.
 */
export async function handOverHost(tabId: string, _next: string): Promise<void> {
  await putBackSettled(tabId);
  if (sync && useChatStore.getState().chats[tabId]) write(tabId, true);
}
