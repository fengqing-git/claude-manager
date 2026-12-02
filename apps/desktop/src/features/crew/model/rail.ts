// The task rail's groups (docs/crew.md〈介面〉): what needs the person first, then what works,
// what 監工 has to handle, what waits (folded together when several wait for the same thing),
// and at the end what is closed, which is read by pages elsewhere.
import type { CrewTask, CrewWaitReason } from '@/ipc/types';
import { workerKey } from './workers';

export type RailGroupId = 'you' | 'working' | 'lead' | 'waiting';

export const RAIL_GROUPS: readonly RailGroupId[] = ['you', 'working', 'lead', 'waiting'];

/** As many tasks of one member that wait for one thing share a row. */
export const FOLD_FROM = 3;

/** One task, or several that wait for the same thing. */
export type RailRow =
  | { kind: 'task'; key: string; task: CrewTask }
  | {
      kind: 'fold';
      key: string;
      reason: CrewWaitReason;
      capacity?: string;
      until?: string;
      member: string;
      tasks: CrewTask[];
    };

export interface RailGroup {
  id: RailGroupId;
  rows: RailRow[];
  count: number;
}

export interface RailScope {
  /** One goal's tasks only. */
  goal: string | null;
  /** One member card's tasks only. */
  member: string | null;
}

export function groupOf(task: CrewTask): RailGroupId | null {
  if (task.state === 'closed') return null;
  if (task.next === 'you') return 'you';
  switch (task.state) {
    case 'working':
      return 'working';
    case 'waiting':
      return 'waiting';
    default:
      return 'lead';
  }
}

/** What a waiting task waits for, said the same for tasks that may share a row. */
function waitKey(task: CrewTask): string | null {
  const wait = task.wait;
  if (!wait) return null;
  switch (wait.reason) {
    case 'capacity':
      return `capacity:${wait.capacity ?? ''}`;
    case 'resting':
      return `resting:${workerKey(task.worker)}`;
    case 'seat':
      return `seat:${task.member ?? task.memberName}`;
    case 'memory':
      if (wait.short === 'files') return 'files';
      return wait.short === 'linux' || wait.short === 'connections'
        ? `${wait.short}:${workerKey(task.worker)}`
        : 'memory';
    case 'paused':
      return 'paused';
    case 'folder':
      return `folder:${workerKey(task.worker)}`;
    // Each names its own tasks.
    case 'dependency':
      return null;
  }
}

function foldWaiting(tasks: readonly CrewTask[]): RailRow[] {
  const shared = new Map<string, CrewTask[]>();
  for (const task of tasks) {
    const key = waitKey(task);
    if (key) shared.set(key, [...(shared.get(key) ?? []), task]);
  }
  const rows: RailRow[] = [];
  const folded = new Set<string>();
  for (const task of tasks) {
    const key = waitKey(task);
    const group = key ? (shared.get(key) ?? []) : [];
    const wait = task.wait;
    if (!key || !wait || group.length < FOLD_FROM) {
      rows.push({ kind: 'task', key: task.id, task });
      continue;
    }
    if (folded.has(key)) continue;
    folded.add(key);
    rows.push({
      kind: 'fold',
      key: `fold:${key}`,
      reason: wait.reason,
      member: task.memberName,
      tasks: group,
      ...(wait.capacity ? { capacity: wait.capacity } : {}),
      ...(wait.until ? { until: wait.until } : {}),
    });
  }
  return rows;
}

const ORDER: Readonly<Record<RailGroupId, (a: CrewTask, b: CrewTask) => number>> = {
  // The longest waiting for an answer first.
  you: (a, b) => a.since.localeCompare(b.since),
  // In the order they started, so rows keep their place while they work.
  working: (a, b) =>
    (a.startedAt ?? '').localeCompare(b.startedAt ?? '') || a.id.localeCompare(b.id),
  lead: (a, b) => b.since.localeCompare(a.since),
  waiting: (a, b) => a.createdAt.localeCompare(b.createdAt) || a.id.localeCompare(b.id),
};

/** The rail's groups that have something, in order. */
export function railOf(tasks: readonly CrewTask[], scope: RailScope): RailGroup[] {
  const found = new Map<RailGroupId, CrewTask[]>();
  for (const task of tasks) {
    if (scope.goal !== null && task.goal !== scope.goal) continue;
    if (scope.member !== null && task.member !== scope.member) continue;
    const id = groupOf(task);
    if (id) found.set(id, [...(found.get(id) ?? []), task]);
  }
  return RAIL_GROUPS.flatMap((id) => {
    const mine = (found.get(id) ?? []).toSorted(ORDER[id]);
    if (mine.length === 0) return [];
    const rows =
      id === 'waiting'
        ? foldWaiting(mine)
        : mine.map((task): RailRow => ({ kind: 'task', key: task.id, task }));
    return [{ id, rows, count: mine.length }];
  });
}
