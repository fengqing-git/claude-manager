// Rows and turns grouped again on every event, with what did not change kept as the very same
// objects: the transcript's memoized rows and turns then skip all but what a streamed chunk
// touched (`TurnView`, `RowView`).
import { useEffect, useMemo, useRef } from 'react';
import type { ChatItem } from '../chatModel';
import { useCrewCards } from '../crew/crewCardsScope';
import { groupRows, type Row, type Segment, segmentRows, segmentStartBefore } from './rows';

function sameMembers<T>(a: readonly T[], b: readonly T[]): boolean {
  return a === b || (a.length === b.length && a.every((value, at) => value === b[at]));
}

function sameNames(a?: ReadonlyMap<string, string>, b?: ReadonlyMap<string, string>): boolean {
  return a?.size === b?.size && [...(a ?? [])].every(([id, name]) => b?.get(id) === name);
}

/** Whether a row grouped again draws exactly what `was` drew. Item rows are their items. */
function isSameRow(row: Row, was: Row): boolean {
  if (row === was) return true;
  switch (row.kind) {
    case 'tools':
      return (
        was.kind === 'tools' &&
        sameMembers(row.entries, was.entries) &&
        sameMembers(row.tools, was.tools) &&
        sameNames(row.jobs, was.jobs)
      );
    case 'tasks':
      return was.kind === row.kind && sameMembers(row.tools, was.tools);
    case 'crewCard':
      return was.kind === 'crewCard' && row.tool === was.tool;
    default:
      return false;
  }
}

/** `next`, with each row that draws what a row of `previous` drew replaced by that row. */
export function keepUnchangedRows(next: readonly Row[], previous: readonly Row[]): readonly Row[] {
  if (previous.length === 0) return next;
  const byId = new Map(previous.map((row) => [row.id, row]));
  let isSame = next.length === previous.length;
  const kept = next.map((row, at) => {
    const was = byId.get(row.id);
    const shown = was && isSameRow(row, was) ? was : row;
    if (shown !== previous[at]) isSame = false;
    return shown;
  });
  return isSame ? previous : kept;
}

function segmentKey(segment: Segment): string {
  return segment.kind === 'turn' ? segment.key : `${segment.kind}-${segment.row.id}`;
}

function isSameSegment(segment: Segment, was: Segment): boolean {
  if (segment.kind !== 'turn') {
    return was.kind !== 'turn' && was.kind === segment.kind && was.row === segment.row;
  }
  return (
    was.kind === 'turn' &&
    sameMembers(segment.rows, was.rows) &&
    segment.summary === was.summary &&
    segment.hasLine === was.hasLine &&
    segment.answers === was.answers
  );
}

/** `next`, with each segment that holds what one of `previous` held replaced by that one. */
export function keepUnchangedSegments(
  next: readonly Segment[],
  previous: readonly Segment[],
): readonly Segment[] {
  if (previous.length === 0) return next;
  const byKey = new Map(previous.map((segment) => [segmentKey(segment), segment]));
  return next.map((segment) => {
    const was = byKey.get(segmentKey(segment));
    return was && isSameSegment(segment, was) ? was : segment;
  });
}

/** The rows `items` make, unchanged rows kept from the last ones drawn. */
export function useKeptRows(items: readonly ChatItem[]): readonly Row[] {
  const drawn = useRef<readonly Row[]>([]);
  const crewCards = useCrewCards();
  const rows = useMemo(
    () => keepUnchangedRows(groupRows(items, crewCards), drawn.current),
    [items, crewCards],
  );
  useEffect(() => {
    drawn.current = rows;
  }, [rows]);
  return rows;
}

/** The prompts and turns of the rows drawn, all but the first `hidden`; unchanged ones kept. */
export function useKeptSegments(rows: readonly Row[], hidden: number): readonly Segment[] {
  const drawn = useRef<readonly Segment[]>([]);
  const segments = useMemo(() => {
    const start = segmentStartBefore(rows, hidden);
    const shown = hidden > 0 ? rows.slice(hidden) : rows;
    return keepUnchangedSegments(
      segmentRows(shown, start.after, start.isAfterSummary),
      drawn.current,
    );
  }, [rows, hidden]);
  useEffect(() => {
    drawn.current = segments;
  }, [segments]);
  return segments;
}
