import { isFinished as isJobFinished, isWorking } from '@/features/team/jobState';
import type { TeamJob } from '@/ipc/types';
import { type BackgroundTask, isFinished } from '../tasks/taskModel';
import type { TeamRef } from './teamRefs';

export type PanelRow =
  | { kind: 'task'; id: string; task: BackgroundTask }
  | { kind: 'team'; id: string; ref: TeamRef; job: TeamJob };

/** The panel's sections: at work, waiting to be resumed, and what became of the rest. */
export interface PanelRows {
  running: PanelRow[];
  paused: PanelRow[];
  finished: PanelRow[];
}

interface Keyed {
  row: PanelRow;
  /** When it started or ended, in milliseconds; 0 for saved tasks whose times were not kept. */
  at: number;
  order: number;
}

/** This tab's tasks for other accounts that the daemon still lists, with their state. */
export function teamRows(
  refs: readonly TeamRef[],
  jobs: readonly TeamJob[] | undefined,
): Extract<PanelRow, { kind: 'team' }>[] {
  if (!jobs) return [];
  return refs.flatMap((ref) => {
    const job = ref.isCleared ? undefined : jobs.find((candidate) => candidate.id === ref.job);
    return job ? [{ kind: 'team' as const, id: ref.id, ref, job }] : [];
  });
}

/** How many of this tab's tasks are at work now: subagents and commands, and helpers busy. */
export function runningCount(
  tasks: readonly BackgroundTask[],
  refs: readonly TeamRef[],
  jobs: readonly TeamJob[] | undefined,
): number {
  const team = teamRows(refs, jobs).filter((row) => isWorking(row.job.state)).length;
  return tasks.filter((task) => task.state === 'running').length + team;
}

/**
 * Background tasks and tasks handed to other accounts in one list. Those at work in the order
 * they started; paused ones apart, since only the person or the leader moves them on; the
 * ended ones latest first, saved ones keeping the session's order.
 */
export function panelRows(
  tasks: readonly BackgroundTask[],
  refs: readonly TeamRef[],
  jobs: readonly TeamJob[] | undefined,
): PanelRows {
  const running: Keyed[] = [];
  const paused: Keyed[] = [];
  const finished: Keyed[] = [];
  tasks.forEach((task, order) => {
    if (task.isCleared) return;
    const row: PanelRow = { kind: 'task', id: task.id, task };
    if (isFinished(task)) finished.push({ row, at: task.endedAt ?? task.startedAt ?? 0, order });
    else running.push({ row, at: task.startedAt ?? 0, order });
  });
  teamRows(refs, jobs).forEach((row, index) => {
    const order = tasks.length + index;
    const { state, createdAt, updatedAt } = row.job;
    if (isJobFinished(state)) finished.push({ row, at: Date.parse(updatedAt), order });
    else if (state === 'paused') paused.push({ row, at: Date.parse(createdAt), order });
    else running.push({ row, at: Date.parse(createdAt), order });
  });
  const rows = (list: Keyed[]) => list.map((keyed) => keyed.row);
  const oldestFirst = (a: Keyed, b: Keyed) => a.at - b.at || a.order - b.order;
  return {
    running: rows(running.sort(oldestFirst)),
    paused: rows(paused.sort(oldestFirst)),
    finished: rows(finished.sort((a, b) => b.at - a.at || b.order - a.order)),
  };
}
