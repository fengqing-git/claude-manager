// What the 協作 page sets into a goal's conversation: a line where another account took the lead,
// placed by when it happened among the chat's rows, and a head where 駕駛員 starts to answer.
import { isResumedMark } from '@/features/claudeChat/transcript/resumedMarks';
import { firstItemOf, type OwnRow, type Row } from '@/features/claudeChat/transcript/rows';
import type { TeamLeadChange } from '@/ipc/types';

export interface LeadEvent {
  id: string;
  at: number;
  change: TeamLeadChange;
}

export interface LeadEventRow extends OwnRow {
  event: LeadEvent;
}

export function isLeadEventRow(row: Row): row is LeadEventRow {
  return row.kind === 'own' && 'event' in row;
}

/** Where 駕駛員 starts to answer in a turn: its tile and name, then what it said and did. */
export interface SayHeadRow extends OwnRow {
  say: {
    /** The row it heads, whose time it tells. */
    item: string;
    /** The first answer, or the first after 駕駛員 changed: it names who answers, not when. */
    namesWho: boolean;
  };
}

export function isSayHeadRow(row: Row): row is SayHeadRow {
  return row.kind === 'own' && 'say' in row;
}

export function leadEvents(changes: readonly TeamLeadChange[] | undefined): LeadEvent[] {
  return (changes ?? [])
    .map((change) => ({ id: `lead-change-${change.at}`, at: Date.parse(change.at), change }))
    .filter((event) => Number.isFinite(event.at))
    .sort((first, second) => first.at - second.at);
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
    const at = row.kind === 'own' ? null : timeOf(firstItemOf(row));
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

/** Rows of 駕駛員's own: what it said, thought and called. */
function isLeadsOwn(row: Row): boolean {
  switch (row.kind) {
    case 'assistant':
    case 'thinking':
    case 'tools':
    case 'tasks':
    case 'crewCard':
    case 'crewSteps':
      return true;
    default:
      return false;
  }
}

/** A row after which 駕駛員 answers anew: the person's words, a turn's end, a resumed mark. */
function endsTurn(row: Row): boolean {
  return (
    row.kind === 'user' ||
    row.kind === 'turn_summary' ||
    (row.kind === 'own' && row.isPrompt === true) ||
    isResumedMark(row)
  );
}

/**
 * The rows with a head before the first of 駕駛員's own rows in each turn. The first head, and the
 * first after a change of 駕駛員, name who answers; the others tell when.
 */
export function withSayHeads(rows: readonly Row[]): readonly Row[] {
  const placed: Row[] = [];
  let isHeaded = false;
  let namesWho = true;
  for (const row of rows) {
    if (endsTurn(row)) isHeaded = false;
    if (isLeadEventRow(row)) namesWho = true;
    if (!isHeaded && isLeadsOwn(row)) {
      const item = firstItemOf(row);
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
  return isLeadEventRow(kept) && isLeadEventRow(row) && kept.event.change === row.event.change;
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
