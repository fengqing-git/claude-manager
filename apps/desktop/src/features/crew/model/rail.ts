// The task rail's groups (docs/crew.md〈介面〉): what waits for the person is set apart on top;
// the rest folds by how it stands, or by who does it. Tasks that wait for the same thing share
// a row. What is closed is read by pages elsewhere.
import type { CrewMember, CrewStopReason, CrewTask, CrewWaitReason } from '@/ipc/types';
import { workerKey } from './workers';

/** How a task that does not wait for the person stands, as the rail groups it. */
export type StatusGroupId = 'working' | 'verify' | 'stopped' | 'asking' | 'waiting';

export type RailGroupId = 'you' | StatusGroupId;

/** The folding groups, in the order they show. */
export const STATUS_GROUPS: readonly StatusGroupId[] = [
  'working',
  'verify',
  'stopped',
  'asking',
  'waiting',
];

/** Whether the rail folds by how tasks stand or by who does them. */
export type RailBy = 'status' | 'member';

/** As many tasks of one member that wait for one thing share a row. */
export const FOLD_FROM = 3;

/** Two versions of one spec in the same group already share a row. */
const VARIANTS_FROM = 2;

/** One task, or several that share a row: they wait for the same thing, or have one spec. */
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
    }
  /** Members given the same spec, to compare. */
  | { kind: 'variants'; key: string; group: string; tasks: CrewTask[] };

export type SharedRow = Exclude<RailRow, { kind: 'task' }>;

interface GroupBase {
  /** `status:<group>` or `member:<card>`: what the person's folding of it is kept by. */
  key: string;
  /** Every task it holds, those sharing a row included. */
  tasks: CrewTask[];
  rows: RailRow[];
}

export type RailGroup = GroupBase &
  (
    | { by: 'status'; status: StatusGroupId }
    /** `member` is gone once its card is. */
    | { by: 'member'; member: CrewMember | undefined; name: string }
  );

export interface Rail {
  /** What waits for the person, the longest waiting first. */
  you: CrewTask[];
  /** The folding groups that have something, in order. */
  groups: RailGroup[];
}

export interface RailScope {
  /** One goal's tasks only. */
  goal: string | null;
  /** One member card's tasks only. */
  member: string | null;
  /** Tasks the tray speaks of without showing them: they are listed where they stand. */
  aside?: ReadonlySet<string>;
}

export function groupOf(task: CrewTask): RailGroupId | null {
  if (task.state === 'closed') return null;
  if (task.next === 'you') return 'you';
  switch (task.state) {
    case 'working':
      return 'working';
    case 'done':
      return 'verify';
    case 'stopped':
      return 'stopped';
    case 'asking':
      return 'asking';
    default:
      return 'waiting';
  }
}

/** Stops someone chose, which are no trouble: the person, 駕駛員, a plugin, an update. */
const CHOSEN_STOPS: ReadonlySet<CrewStopReason> = new Set([
  'by_you',
  'by_lead',
  'by_plugin',
  'update',
]);

/** Stopped because something went wrong. */
export function isTrouble(task: CrewTask): boolean {
  return task.state === 'stopped' && !(task.stop && CHOSEN_STOPS.has(task.stop.reason));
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
    case 'quota':
      return `quota:${workerKey(task.worker)}`;
    case 'chats':
      return 'chats';
    // A dependency or a hand-in names its own tasks, a condition is its own.
    case 'dependency':
    case 'hand_in':
    case 'condition':
      return null;
  }
}

function gathered(
  tasks: readonly CrewTask[],
  keyOf: (task: CrewTask) => string | null | undefined,
): Map<string, CrewTask[]> {
  const shared = new Map<string, CrewTask[]>();
  for (const task of tasks) {
    const key = keyOf(task);
    if (key) shared.set(key, [...(shared.get(key) ?? []), task]);
  }
  return shared;
}

/** What the tasks of one row have in common. */
type Shared = { by: 'variant'; group: string; key: string } | { by: 'wait'; key: string };

/** The row some tasks share, standing where the first of them stood. */
function sharedRow(shared: Shared, within: string, tasks: CrewTask[]): SharedRow | null {
  const key = `fold:${within}:${shared.key}`;
  if (shared.by === 'variant') {
    const ordered = tasks.toSorted((a, b) => (a.variant?.index ?? 0) - (b.variant?.index ?? 0));
    return { kind: 'variants', key, group: shared.group, tasks: ordered };
  }
  const [first] = tasks;
  const wait = first?.wait;
  if (!first || !wait) return null;
  return {
    kind: 'fold',
    key,
    reason: wait.reason,
    member: first.memberName,
    tasks,
    ...(wait.capacity ? { capacity: wait.capacity } : {}),
    ...(wait.until ? { until: wait.until } : {}),
  };
}

/**
 * A group's rows: versions of one spec share one, and waiting tasks that wait for the same
 * thing do too.
 */
function rowsOf(tasks: readonly CrewTask[], within: string): RailRow[] {
  const specs = gathered(tasks, (task) => task.variant?.group);
  const sharedBy = (task: CrewTask): Shared | null => {
    const group = task.variant?.group;
    if (group !== undefined && (specs.get(group)?.length ?? 0) >= VARIANTS_FROM) {
      return { by: 'variant', group, key: `variant:${group}` };
    }
    const key = groupOf(task) === 'waiting' ? waitKey(task) : null;
    return key ? { by: 'wait', key } : null;
  };
  const alike = gathered(tasks, (task) => sharedBy(task)?.key);
  const rows: RailRow[] = [];
  const placed = new Set<string>();
  for (const task of tasks) {
    const shared = sharedBy(task);
    const group = shared ? (alike.get(shared.key) ?? []) : [];
    const from = shared?.by === 'variant' ? VARIANTS_FROM : FOLD_FROM;
    if (!shared || group.length < from) {
      rows.push({ kind: 'task', key: task.id, task });
      continue;
    }
    if (placed.has(shared.key)) continue;
    placed.add(shared.key);
    const row = sharedRow(shared, within, group);
    if (row) rows.push(row);
  }
  return rows;
}

/** The tasks in the order their rows show them, a shared row's tasks together. */
const tasksOf = (rows: readonly RailRow[]): CrewTask[] =>
  rows.flatMap((row) => (row.kind === 'task' ? [row.task] : row.tasks));

/** The scheduler's own order among waiting tasks; ones it has not ranked come last. */
const rankOf = (task: CrewTask) => task.wait?.order ?? Number.MAX_SAFE_INTEGER;

const ORDER: Readonly<Record<RailGroupId, (a: CrewTask, b: CrewTask) => number>> = {
  // The longest waiting for an answer first.
  you: (a, b) => a.since.localeCompare(b.since),
  // In the order they started, so rows keep their place while they work.
  working: (a, b) =>
    (a.startedAt ?? '').localeCompare(b.startedAt ?? '') || a.id.localeCompare(b.id),
  verify: (a, b) => b.since.localeCompare(a.since),
  stopped: (a, b) => b.since.localeCompare(a.since),
  asking: (a, b) => a.since.localeCompare(b.since),
  waiting: (a, b) =>
    rankOf(a) - rankOf(b) || a.createdAt.localeCompare(b.createdAt) || a.id.localeCompare(b.id),
};

/** The open tasks of the scope by group, each in its group's order. */
function sorted(tasks: readonly CrewTask[], scope: RailScope): Map<RailGroupId, CrewTask[]> {
  const found = new Map<RailGroupId, CrewTask[]>();
  for (const task of tasks) {
    if (scope.goal !== null && task.goal !== scope.goal) continue;
    if (scope.member !== null && task.member !== scope.member) continue;
    const id = scope.aside?.has(task.id) ? groupOf({ ...task, next: 'itself' }) : groupOf(task);
    if (id) found.set(id, [...(found.get(id) ?? []), task]);
  }
  for (const [id, mine] of found) found.set(id, mine.toSorted(ORDER[id]));
  return found;
}

/** By how each task stands. */
export function railOf(tasks: readonly CrewTask[], scope: RailScope): Rail {
  const found = sorted(tasks, scope);
  const groups = STATUS_GROUPS.flatMap((status): RailGroup[] => {
    const mine = found.get(status);
    if (!mine) return [];
    const key = `status:${status}`;
    const rows = rowsOf(mine, key);
    return [{ by: 'status', status, key, rows, tasks: tasksOf(rows) }];
  });
  return { you: found.get('you') ?? [], groups };
}

/** By who does each task: the cards in the person's order, then the ones gone since. */
export function railByMember(
  tasks: readonly CrewTask[],
  members: readonly CrewMember[],
  scope: RailScope,
): Rail {
  const found = sorted(tasks, scope);
  const cards = new Map(members.map((member) => [member.id, member]));
  const mine = new Map<string, CrewTask[]>();
  for (const status of STATUS_GROUPS) {
    for (const task of found.get(status) ?? []) {
      const key =
        task.member !== undefined && cards.has(task.member)
          ? `member:${task.member}`
          : `member:~${task.memberName}`;
      mine.set(key, [...(mine.get(key) ?? []), task]);
    }
  }
  const order = members.map((member) => `member:${member.id}`);
  const gone = [...mine.keys()].filter((key) => !order.includes(key)).sort();
  const groups = [...order, ...gone].flatMap((key): RailGroup[] => {
    const own = mine.get(key);
    const first = own?.[0];
    if (!own || !first) return [];
    const member = first.member === undefined ? undefined : cards.get(first.member);
    const rows = rowsOf(own, key);
    return [
      {
        by: 'member',
        member,
        name: member?.name ?? first.memberName,
        key,
        rows,
        tasks: tasksOf(rows),
      },
    ];
  });
  return { you: found.get('you') ?? [], groups };
}
