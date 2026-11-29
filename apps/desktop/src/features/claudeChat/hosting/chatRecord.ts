// The chat part of a held tab's record: what the app knows of the conversation that the bridge's
// log cannot tell it again. The daemon keeps it without reading it; the tab side stores it beside
// its own part. Read back from another launch, everything is checked and bounded here, and a
// field that is missing, of the wrong shape or unknown leaves the rest as it was.
import type { ChatLaunch } from '../bridgeSession';
import type { ChatMode, ChatPane } from '../chatModel';
import { MAX_PROMPT_CHARS } from '../composerFiles';
import type { PlanFollowMode } from '../plan/planFollowUp';
import type { RewindPoint } from '../rewind/rewindActions';
import { MAX_TASK_CHARS, type Report, type TurnOutcome } from '../subSession/subSessionModel';
import { isRecord, MAX_NAME_CHARS, name } from '../wireValues';
import type { WorktreeLaunch } from '../worktree/worktreeModel';

export const CHAT_RECORD_VERSION = 1;
/** Well under the host's 256 KiB for the whole record: the tab's own part goes beside it. */
export const MAX_CHAT_RECORD_BYTES = 160 * 1024;
const MAX_CARDS = 200;
const MAX_SUMMARY_CHARS = 2000;
const MAX_REWIND_TEXT_CHARS = 1000;
const MAX_WAITING = 20;
const MAX_WAITING_IMAGES = 5;
const MAX_PARCELS = 32;
/** A parcel's message: a task brief and its wrapping. */
const MAX_PARCEL_CHARS = MAX_TASK_CHARS + 4096;
const MAX_REPLY_CHARS = 1200;
const ID = /^[\w-]{1,100}$/;

/** A message waiting for its turn; `images` are ids of pictures kept on the host. */
export interface WaitingRecord {
  id: string;
  text: string;
  images: string[];
  state: 'waiting' | 'failed';
  /** Some of its pictures could not be kept: it comes back stopped, for the person to look at. */
  isMissingImages?: true;
}

/** What an answered card shows that only the app knew: the plan's mode, the answer's words. */
export interface CardRecord {
  id: string;
  planMode?: PlanFollowMode;
  summary?: string;
}

/** What the app has yet to hand the conversation on another's behalf. */
export type ParcelRecord = { kind: 'report'; report: Report } | { kind: 'message'; text: string };

export interface ChatRecord {
  v: typeof CHAT_RECORD_VERSION;
  /** The last line of the bridge's log the app took in. */
  seenSeq: number;
  launch: ChatLaunch | null;
  /** What the plugin said of the session, for a rejoin whose log no longer has it. */
  cli: string | null;
  session: string | null;
  pane: ChatPane | null;
  draft: string;
  waiting: WaitingRecord[];
  /** Oldest first. */
  cards: CardRecord[];
  rewind: RewindPoint | null;
  outbox: ParcelRecord[];
}

export const EMPTY_CHAT_RECORD: ChatRecord = {
  v: CHAT_RECORD_VERSION,
  seenSeq: 0,
  launch: null,
  cli: null,
  session: null,
  pane: null,
  draft: '',
  waiting: [],
  cards: [],
  rewind: null,
  outbox: [],
};

const MODES: readonly ChatMode[] = ['default', 'acceptEdits', 'plan', 'auto', 'bypass'];
const PLAN_MODES: readonly PlanFollowMode[] = ['auto', 'acceptEdits', 'default'];
const OUTCOMES: readonly TurnOutcome[] = [
  'answer',
  'aborted',
  'error',
  'other',
  'unstarted',
  'plain',
  'plainUnstarted',
];

function oneOf<T extends string>(value: unknown, allowed: readonly T[]): T | null {
  return allowed.find((item) => item === value) ?? null;
}

function id(value: unknown): string | null {
  return typeof value === 'string' && ID.test(value) ? value : null;
}

function bounded(value: unknown, limit: number): string | null {
  return typeof value === 'string' && value.length <= limit ? value : null;
}

function nullableName(value: unknown): string | null {
  return name(value);
}

function list(value: unknown, limit: number): unknown[] {
  return Array.isArray(value) ? value.slice(0, limit) : [];
}

function parseWorktree(raw: unknown): WorktreeLaunch | null {
  if (!isRecord(raw)) return null;
  const base = raw.base === 'fresh' || raw.base === 'head' ? raw.base : null;
  if (base === null || typeof raw.setsBase !== 'boolean' || typeof raw.isExisting !== 'boolean') {
    return null;
  }
  const worktreeName = raw.name === null ? null : name(raw.name);
  if (worktreeName === null && raw.name !== null) return null;
  return { name: worktreeName, base, setsBase: raw.setsBase, isExisting: raw.isExisting };
}

function parseLaunch(raw: unknown): ChatLaunch | null {
  if (!isRecord(raw)) return null;
  const launch: ChatLaunch = {
    resume: id(raw.resume),
    fork: raw.fork === true,
    claim: id(raw.claim),
    mode: oneOf(raw.mode, MODES),
    worktree: parseWorktree(raw.worktree),
  };
  // Absent until the bridge was ready, and then the launch's own: null is a value there.
  if ('model' in raw) launch.model = nullableName(raw.model);
  if ('effort' in raw) launch.effort = nullableName(raw.effort);
  return launch;
}

function parseWaiting(raw: unknown): WaitingRecord | null {
  if (!isRecord(raw)) return null;
  const entryId = id(raw.id);
  const text = bounded(raw.text, MAX_PROMPT_CHARS);
  if (entryId === null || text === null) return null;
  const images = list(raw.images, MAX_WAITING_IMAGES).flatMap((image) => id(image) ?? []);
  const isMissing = raw.isMissingImages === true || images.length !== list(raw.images, 99).length;
  return {
    id: entryId,
    text,
    images,
    state: raw.state === 'failed' ? 'failed' : 'waiting',
    ...(isMissing ? { isMissingImages: true as const } : {}),
  };
}

function parseCard(raw: unknown): CardRecord | null {
  if (!isRecord(raw)) return null;
  const cardId = id(raw.id);
  if (cardId === null) return null;
  const planMode = oneOf(raw.planMode, PLAN_MODES);
  const summary = bounded(raw.summary, MAX_SUMMARY_CHARS);
  return {
    id: cardId,
    ...(planMode ? { planMode } : {}),
    ...(summary ? { summary } : {}),
  };
}

function parseRewind(raw: unknown): RewindPoint | null {
  if (!isRecord(raw)) return null;
  const promptId = id(raw.promptId);
  const text = bounded(raw.text, MAX_REWIND_TEXT_CHARS);
  if (promptId === null || text === null) return null;
  return { promptId, ref: id(raw.ref) ?? undefined, text };
}

function parseParcel(raw: unknown): ParcelRecord | null {
  if (!isRecord(raw)) return null;
  if (raw.kind === 'message') {
    const text = bounded(raw.text, MAX_PARCEL_CHARS);
    return text ? { kind: 'message', text } : null;
  }
  if (raw.kind !== 'report' || !isRecord(raw.report)) return null;
  const { report } = raw;
  const reportId = id(report.id);
  const title = bounded(report.title, MAX_NAME_CHARS);
  const outcome = oneOf(report.outcome, OUTCOMES);
  const reply = bounded(report.reply, MAX_REPLY_CHARS);
  if (reportId === null || title === null || outcome === null || reply === null) return null;
  return { kind: 'report', report: { id: reportId, title, outcome, reply } };
}

/** The chat part as another launch left it; anything unreadable reads as not there. */
export function parseChatRecord(raw: unknown): ChatRecord {
  if (!isRecord(raw) || (raw.v !== undefined && raw.v !== CHAT_RECORD_VERSION)) {
    return EMPTY_CHAT_RECORD;
  }
  const seenSeq =
    typeof raw.seenSeq === 'number' && Number.isSafeInteger(raw.seenSeq) && raw.seenSeq > 0
      ? raw.seenSeq
      : 0;
  return {
    v: CHAT_RECORD_VERSION,
    seenSeq,
    launch: parseLaunch(raw.launch),
    cli: nullableName(raw.cli),
    session: id(raw.session),
    pane: raw.pane === 'chat' || raw.pane === 'terminal' ? raw.pane : null,
    draft: bounded(raw.draft, MAX_PROMPT_CHARS) ?? '',
    waiting: list(raw.waiting, MAX_WAITING).flatMap((entry) => parseWaiting(entry) ?? []),
    cards: list(raw.cards, MAX_CARDS).flatMap((card) => parseCard(card) ?? []),
    rewind: parseRewind(raw.rewind),
    outbox: list(raw.outbox, MAX_PARCELS).flatMap((parcel) => parseParcel(parcel) ?? []),
  };
}

const encoder = new TextEncoder();

export function recordBytes(record: ChatRecord): number {
  return encoder.encode(JSON.stringify(record)).length;
}

/** A card's own part, cut to what the record keeps. */
export function cardRecord(card: CardRecord): CardRecord | null {
  if (!ID.test(card.id) || (!card.planMode && !card.summary)) return null;
  return {
    id: card.id,
    ...(card.planMode ? { planMode: card.planMode } : {}),
    ...(card.summary ? { summary: card.summary.slice(0, MAX_SUMMARY_CHARS) } : {}),
  };
}

export function rewindRecord(point: RewindPoint | null): RewindPoint | null {
  return point && { ...point, text: point.text.slice(0, MAX_REWIND_TEXT_CHARS) };
}

/**
 * The record cut to fit `MAX_CHAT_RECORD_BYTES`. What goes first: answered cards' words, oldest
 * first; then the draft; then parcels, oldest first; then waiting messages, newest first, so what
 * is kept still goes in the order it was written. A message that no longer fits is only no longer
 * kept for a later launch: nothing is refused for it.
 */
export function boundChatRecord(record: ChatRecord, limit = MAX_CHAT_RECORD_BYTES): ChatRecord {
  let excess = recordBytes(record) - limit;
  if (excess <= 0) return record;
  const cards = dropped(record.cards, excess);
  excess -= cards.bytes;
  const draft = excess > 0 ? '' : record.draft;
  if (draft !== record.draft) excess -= bytesOf(record.draft);
  const parcels = excess > 0 ? dropped(record.outbox, excess) : { count: 0, bytes: 0 };
  excess -= parcels.bytes;
  const waiting =
    excess > 0 ? dropped([...record.waiting].reverse(), excess) : { count: 0, bytes: 0 };
  const isCut = cards.count + parcels.count + waiting.count > 0 || draft !== record.draft;
  if (!isCut) return record;
  const bounded: ChatRecord = {
    ...record,
    cards: record.cards.slice(cards.count),
    draft,
    outbox: record.outbox.slice(parcels.count),
    waiting: record.waiting.slice(0, record.waiting.length - waiting.count),
  };
  // The estimates may come out a little short: another pass settles what they missed.
  return boundChatRecord(bounded, limit);
}

function bytesOf(value: unknown): number {
  return encoder.encode(JSON.stringify(value)).length;
}

/** How many of `items`, from the first, make up at least `excess` bytes, and what they come to. */
function dropped(items: readonly unknown[], excess: number): { count: number; bytes: number } {
  let count = 0;
  let bytes = 0;
  while (bytes < excess && count < items.length) {
    bytes += bytesOf(items[count]) + 1;
    count += 1;
  }
  return { count, bytes };
}
