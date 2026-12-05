// What the app hands a conversation on another's behalf: a sub-session's task, a sub-session's
// report to its parent, a parent's message to a sub-session. Each goes in through the message
// box's own path, and only once the conversation is idle, nothing waits in its list and nothing
// is written in its box: it never goes over the person's words, nor into a turn under way.
// Reports that wait together go as one message, the latest of each sub-session's.
import { useTerminalStore } from '@/features/terminal/terminalStore';
import { isBusy } from '../chatModel';
import { useChatStore } from '../chatStore';
import { readDraft, useDraftStore } from '../draft/draftStore';
import { noteRecordChange } from '../hosting/recordSignals';
import { dropRelayed, expectRelayed } from './startConsent';
import { type Report, reportMessage } from './subSessionModel';

/** Lets the person's own list go first when a turn ends, and a hand-over settle. */
const SETTLE_MS = 700;
/** The terminal's box had words in it, or the plugin did not answer: try again later. */
const RETRY_MS = 4000;
const MAX_PARCELS = 32;

export type Parcel =
  | { kind: 'report'; report: Report }
  /** A task or a parent's message: goes as written, alone. */
  | { kind: 'message'; text: string };

const outbox = new Map<string, Parcel[]>();
/** What is on its way into each conversation right now. */
const going = new Map<string, ReadonlySet<Parcel>>();
const timers = new Map<string, number>();
let isWatching = false;

/** The words of the next delivery, and how many parcels they take. */
export function nextDelivery(parcels: readonly Parcel[]): { text: string; count: number } | null {
  const [head] = parcels;
  if (!head) return null;
  if (head.kind === 'message') return { text: head.text, count: 1 };
  let count = 0;
  while (parcels[count]?.kind === 'report') count += 1;
  const reports = parcels.slice(0, count).flatMap((parcel) => {
    return parcel.kind === 'report' ? [parcel.report] : [];
  });
  return { text: reportMessage(reports), count };
}

/** Whether the conversation can take a message from the app now. */
export function canTake(tabId: string): boolean {
  const chat = useChatStore.getState().chats[tabId];
  const tab = useTerminalStore.getState().tabs[tabId];
  if (chat?.phase !== 'active' || tab?.phase !== 'ready' || isBusy(chat)) return false;
  if (chat.waiting.length > 0 || chat.attention !== null || chat.pendingRewind !== null) {
    return false;
  }
  if (chat.items.some((item) => item.kind === 'request' && item.state === 'pending')) return false;
  const draft = readDraft(tabId);
  return draft.text.trim() === '' && draft.images.length === 0 && draft.files.length === 0;
}

function schedule(tabId: string, delay: number): void {
  if (timers.has(tabId)) return;
  timers.set(
    tabId,
    window.setTimeout(() => {
      timers.delete(tabId);
      void deliver(tabId);
    }, delay),
  );
}

async function deliver(tabId: string): Promise<void> {
  const parcels = outbox.get(tabId);
  if (!parcels?.length || going.has(tabId) || !canTake(tabId)) return;
  const next = nextDelivery(parcels);
  if (!next) return;
  // What goes, by itself: a newer report may take an older one's place while this one goes in.
  const sending = new Set(parcels.slice(0, next.count));
  going.set(tabId, sending);
  try {
    // Imported late: the box's path brings in the terminal.
    const { sendMessage } = await import('../composerSend');
    if (!canTake(tabId)) return;
    // Heard back as the conversation's message, it is not the person's: it lets no start go.
    expectRelayed(tabId);
    const isSent = await sendMessage(tabId, next.text, [], { isRelayed: true });
    if (isSent) {
      const left = (outbox.get(tabId) ?? []).filter((parcel) => !sending.has(parcel));
      if (left.length > 0) outbox.set(tabId, left);
      else outbox.delete(tabId);
      going.delete(tabId);
      noteRecordChange(tabId, true);
    } else {
      dropRelayed(tabId);
      schedule(tabId, RETRY_MS);
    }
  } finally {
    going.delete(tabId);
  }
}

function watch(): void {
  if (isWatching) return;
  isWatching = true;
  const look = () => {
    for (const tabId of outbox.keys()) if (canTake(tabId)) schedule(tabId, SETTLE_MS);
  };
  useChatStore.subscribe(look);
  useDraftStore.subscribe(look);
  useTerminalStore.subscribe(look);
}

/** A report of the same sub-session still waiting. */
function isSameParcel(waiting: Parcel, parcel: Parcel): boolean {
  return (
    waiting.kind === 'report' && parcel.kind === 'report' && waiting.report.id === parcel.report.id
  );
}

/**
 * Hands a parcel to a conversation: now if it can take it, else once it can. A report replaces
 * one of the same sub-session still waiting. False when too much waits there already.
 */
export function post(tabId: string, parcel: Parcel): boolean {
  watch();
  const parcels = outbox.get(tabId) ?? [];
  const kept = parcels.filter((other) => !isSameParcel(other, parcel));
  if (kept.length >= MAX_PARCELS) return false;
  outbox.set(tabId, [...kept, parcel]);
  noteRecordChange(tabId, true);
  if (canTake(tabId)) schedule(tabId, SETTLE_MS);
  return true;
}

/** How many parcels wait for a conversation. */
export function waitingFor(tabId: string): number {
  return outbox.get(tabId)?.length ?? 0;
}

/** What waits for a conversation, oldest first. */
export function outboxOf(tabId: string): readonly Parcel[] {
  return outbox.get(tabId) ?? [];
}

/** The conversation is gone: nothing more goes to it. */
export function forgetOutbox(tabId: string): void {
  outbox.delete(tabId);
  window.clearTimeout(timers.get(tabId));
  timers.delete(tabId);
}
