// The lines the 協作 page sets into a main conversation: each lead change (「改由 Personal 擔任監工」)
// and each of the goal's tasks changing hands, placed by when they happened among the chat's rows.
import { isResumedMark } from '@/features/claudeChat/transcript/resumedMarks';
import type { OwnRow, Row } from '@/features/claudeChat/transcript/rows';
import type { TeamActivity, TeamLeadChange, TeamSuggestion } from '@/ipc/types';
import { isGoalFlowLine } from '../integration/activityWords';

export type LeadEvent =
  | { kind: 'lead'; id: string; at: number; change: TeamLeadChange }
  | { kind: 'handover'; id: string; at: number; entry: TeamActivity }
  | { kind: 'rerouted'; id: string; at: number; entry: TeamActivity }
  | { kind: 'suggestion'; id: string; at: number; card: TeamSuggestion }
  /** A merge of the goal stopped, its final checks ran, or the person landed it. */
  | { kind: 'flow'; id: string; at: number; entry: TeamActivity };

export interface LeadEventRow extends OwnRow {
  event: LeadEvent;
}

export function isLeadEventRow(row: Row): row is LeadEventRow {
  return row.kind === 'own' && 'event' in row;
}

/** Where 監工 starts to answer in a turn: its tile and name, then what it said and did. */
export interface SayHeadRow extends OwnRow {
  say: {
    /** The row it heads, whose time it tells. */
    item: string;
    /** The first answer, or the first after 監工 changed: it names who answers, not when. */
    namesWho: boolean;
  };
}

export function isSayHeadRow(row: Row): row is SayHeadRow {
  return row.kind === 'own' && 'say' in row;
}

/**
 * What the 協作 page sets into a goal's conversation: its lead changes, its tasks changing hands
 * or moving to another role, the suggestion cards it made (`cards` are the goal's own), and —
 * given the goal — its merges that stopped, its final checks and its landing, each where it
 * happened.
 */
export function leadEvents(
  changes: readonly TeamLeadChange[] | undefined,
  activity: readonly TeamActivity[] | undefined,
  goalJobs: ReadonlySet<string>,
  cards: readonly TeamSuggestion[] = [],
  goal?: string,
): LeadEvent[] {
  const events: LeadEvent[] = [];
  for (const change of changes ?? []) {
    const at = Date.parse(change.at);
    if (Number.isFinite(at))
      events.push({ kind: 'lead', id: `lead-change-${change.at}`, at, change });
  }
  for (const entry of activity ?? []) {
    const kind = entry.what.kind;
    if (goal !== undefined && isGoalFlowLine(entry, goal, goalJobs)) {
      const at = Date.parse(entry.at);
      if (Number.isFinite(at)) events.push({ kind: 'flow', id: `flow-${entry.seq}`, at, entry });
      continue;
    }
    if (kind !== 'handedOver' && kind !== 'rerouted') continue;
    if (!entry.job || !goalJobs.has(entry.job)) continue;
    const at = Date.parse(entry.at);
    if (!Number.isFinite(at)) continue;
    events.push(
      kind === 'handedOver'
        ? { kind: 'handover', id: `handover-${entry.seq}`, at, entry }
        : { kind: 'rerouted', id: `rerouted-${entry.seq}`, at, entry },
    );
  }
  for (const card of cards) {
    const at = Date.parse(card.createdAt);
    if (Number.isFinite(at))
      events.push({ kind: 'suggestion', id: `suggestion-${card.id}`, at, card });
  }
  return events.sort((first, second) => first.at - second.at);
}

/** The item a row stands for first, whose time places it. */
export function firstItem(row: Row): string | null {
  switch (row.kind) {
    case 'tools':
    case 'tasks':
    case 'teamSteps':
      return row.tools[0]?.id ?? null;
    case 'teamTask':
      return row.tool.id;
    case 'own':
      return null;
    default:
      return row.id;
  }
}

/**
 * The chat's rows with the events among them: each before the first row that came after it, the
 * rest at the end. A row whose time is not known stays where it is.
 */
export function withLeadEvents(
  rows: readonly Row[],
  events: readonly LeadEvent[],
  timeOf: (item: string) => number | null,
): readonly Row[] {
  if (events.length === 0) return rows;
  const placed: Row[] = [];
  let next = 0;
  for (const row of rows) {
    const id = firstItem(row);
    const at = id === null ? null : timeOf(id);
    while (at !== null && next < events.length && (events[next] as LeadEvent).at <= at) {
      placed.push(eventRow(events[next] as LeadEvent));
      next += 1;
    }
    placed.push(row);
  }
  for (; next < events.length; next += 1) placed.push(eventRow(events[next] as LeadEvent));
  return placed;
}

function eventRow(event: LeadEvent): LeadEventRow {
  return { kind: 'own', id: event.id, event };
}

/** Rows of 監工's own: what it said, thought and called. */
function isLeadsOwn(row: Row): boolean {
  switch (row.kind) {
    case 'assistant':
    case 'thinking':
    case 'tools':
    case 'tasks':
    case 'teamTask':
    case 'teamSteps':
      return true;
    default:
      return false;
  }
}

/** A row after which 監工 answers anew: the person's words, a turn's end, a resumed mark. */
function endsTurn(row: Row): boolean {
  return (
    row.kind === 'user' ||
    row.kind === 'turn_summary' ||
    (row.kind === 'own' && row.isPrompt === true) ||
    isResumedMark(row)
  );
}

/**
 * The rows with a head before the first of 監工's own rows in each turn. The first head, and the
 * first after a change of 監工, name who answers; the others tell when.
 */
export function withSayHeads(rows: readonly Row[]): readonly Row[] {
  const placed: Row[] = [];
  let isHeaded = false;
  let namesWho = true;
  for (const row of rows) {
    if (endsTurn(row)) isHeaded = false;
    if (isLeadEventRow(row) && row.event.kind === 'lead') namesWho = true;
    if (!isHeaded && isLeadsOwn(row)) {
      const item = firstItem(row) ?? row.id;
      const head: SayHeadRow = { kind: 'own', id: `say-${row.id}`, say: { item, namesWho } };
      placed.push(head);
      isHeaded = true;
      namesWho = false;
    }
    placed.push(row);
  }
  return placed;
}

function isSameOwnRow(kept: Row, row: Row): boolean {
  if (isSayHeadRow(kept) && isSayHeadRow(row)) {
    return kept.say.item === row.say.item && kept.say.namesWho === row.say.namesWho;
  }
  if (isLeadEventRow(kept) && isLeadEventRow(row)) {
    const [before, now] = [kept.event, row.event];
    if (before.kind === 'lead' && now.kind === 'lead') return before.change === now.change;
    if (before.kind === 'handover' && now.kind === 'handover') return before.entry === now.entry;
    if (before.kind === 'rerouted' && now.kind === 'rerouted') return before.entry === now.entry;
    if (before.kind === 'flow' && now.kind === 'flow') return before.entry === now.entry;
    if (before.kind === 'suggestion' && now.kind === 'suggestion') return before.card === now.card;
  }
  return false;
}

/**
 * The rows with each head and line that reads as it did kept as the object it was: the
 * transcript draws a row again only when its object changes, and these are made anew each time.
 */
export function keepOwnRows(
  rows: readonly Row[],
  before: ReadonlyMap<string, Row>,
): readonly Row[] {
  if (before.size === 0) return rows;
  return rows.map((row) => {
    const kept = before.get(row.id);
    return kept !== undefined && kept !== row && isSameOwnRow(kept, row) ? kept : row;
  });
}

/** The heads and lines among the rows, by id, for `keepOwnRows` the next time. */
export function ownRowsOf(rows: readonly Row[]): ReadonlyMap<string, Row> {
  const own = new Map<string, Row>();
  for (const row of rows) if (isSayHeadRow(row) || isLeadEventRow(row)) own.set(row.id, row);
  return own;
}
