import { useMemo, useRef } from 'react';
import type { ChatItem } from '@/features/claudeChat/chatModel';
import type { Row } from '@/features/claudeChat/transcript/rows';
import type { TeamJobEvent, TeamTodo } from '@/ipc/types';
import { isLiveRow, readTranscript } from './liveModel';
import { keepUnchanged, liveRows } from './liveRows';

export interface LiveView {
  rows: readonly Row[];
  todos: readonly TeamTodo[];
  runStartedAt: number | null;
  /** The last row draws a call still under way, which says the helper is at work by itself. */
  isStepShown: boolean;
  /** The latest thing it did is thinking, rather than working: a call, output, words. */
  isThinking: boolean;
}

function isStepRow(row: Row | undefined): boolean {
  if (!row) return false;
  if (row.kind === 'tools') return row.tools.some((tool) => tool.state === 'running');
  if (isLiveRow(row) && (row.live.kind === 'subagent' || row.live.kind === 'files')) {
    return row.live.call.state === 'running';
  }
  return false;
}

/** The transcript as the chat's rows, items that did not change kept as they were. */
export function useLiveView(events: readonly TeamJobEvent[], isRunning: boolean): LiveView {
  const drawn = useRef<ReadonlyMap<string, ChatItem>>(new Map());
  return useMemo(() => {
    const read = readTranscript(events, isRunning);
    const { entries, items } = keepUnchanged(read.entries, drawn.current);
    drawn.current = items;
    const rows = liveRows(entries);
    return {
      rows,
      todos: read.todos,
      runStartedAt: read.runStartedAt,
      isStepShown: isStepRow(rows[rows.length - 1]),
      isThinking: read.entries[read.entries.length - 1]?.kind === 'thinking',
    };
  }, [events, isRunning]);
}
