// The 派工計畫 card as a flow down one line: the plan's tasks stage by stage, each with where it
// stands, and the plan's count of them by standing for its head.
import { isQuotaWait } from '@/features/team/quotaModel';
import type { TeamJob } from '@/ipc/types';
import { isOnOpenCard, type OpenCards } from '../dispatch/cards';
import type { Plan, PlannedTask } from '../model/plan';

export type PlanRowState =
  | 'self'
  | 'decide'
  | 'running'
  | 'needsYou'
  | 'paused'
  | 'quota'
  | 'review'
  | 'done'
  | 'failed'
  | 'queued'
  | 'planned';

/** Where a row stands: 監工 doing it itself, else its task's state. */
export function planTaskState(
  task: Pick<PlannedTask, 'job' | 'outcome'>,
  open?: OpenCards,
): PlanRowState {
  return task.outcome === 'do_it_yourself' ? 'self' : planRowState(task.job, open);
}

/** `open`: the team's open suggestion cards; a task on a card put aside just waits. */
export function planRowState(job: TeamJob | null, open?: OpenCards): PlanRowState {
  if (!job) return 'planned';
  switch (job.state) {
    case 'waiting_answer':
      return job.question?.to === 'owner' ? 'needsYou' : 'running';
    case 'starting':
    case 'working':
    case 'pausing':
    case 'changes_requested':
      return 'running';
    case 'review':
      return 'review';
    case 'done':
      return 'done';
    case 'failed':
    case 'cancelled':
      return 'failed';
    case 'paused':
      return 'paused';
    case 'queued':
      if (isOnOpenCard(job, open)) return 'decide';
      return isQuotaWait(job) ? 'quota' : 'queued';
  }
}

/** The plan's tasks in the order they follow one another: stage by stage, role by role. */
export function planTasks(plan: Plan): PlannedTask[] {
  return plan.stages.flatMap((stage) => stage.flatMap((node) => node.tasks));
}

export interface PlanCounts {
  running: number;
  waiting: number;
  review: number;
  queued: number;
  done: number;
  failed: number;
}

/** The head's words, in this order: what runs, waits, is to review, queued, done, not finished. */
export const COUNT_ORDER: readonly (keyof PlanCounts)[] = [
  'running',
  'waiting',
  'review',
  'queued',
  'done',
  'failed',
];

export function planCounts(tasks: readonly PlannedTask[], open?: OpenCards): PlanCounts {
  const counts: PlanCounts = { running: 0, waiting: 0, review: 0, queued: 0, done: 0, failed: 0 };
  for (const task of tasks) {
    const state = planTaskState(task, open);
    if (state === 'self') continue;
    if (state === 'running') counts.running += 1;
    else if (['needsYou', 'decide', 'paused', 'quota'].includes(state)) counts.waiting += 1;
    else if (state === 'review') counts.review += 1;
    else if (state === 'done') counts.done += 1;
    else if (state === 'failed') counts.failed += 1;
    else counts.queued += 1;
  }
  return counts;
}

/** The roles of what a task waits for within the plan, each once, in the plan's order. */
export function awaitedRoles(task: PlannedTask, tasks: readonly PlannedTask[]): (string | null)[] {
  const awaited = tasks.filter((other) => task.after.includes(other.key));
  const roles: (string | null)[] = [];
  for (const other of awaited) if (!roles.includes(other.role)) roles.push(other.role);
  return roles;
}

/** A milestone's tasks in the plan (null `name`: 「其他」, those without one) and how far it got. */
export interface PlanGroup {
  key: string;
  name: string | null;
  tasks: PlannedTask[];
  /** Its tasks accepted. */
  done: number;
  /** Its tasks the team does: 監工's own are not counted. */
  total: number;
}

const OTHER = 'other';

/**
 * The plan's tasks by milestone, each group where its first task comes in the flow and those
 * without one last; null when no task names a milestone, so such a plan stays one flow.
 */
export function planGroups(tasks: readonly PlannedTask[]): PlanGroup[] | null {
  if (!tasks.some((task) => task.milestone !== null)) return null;
  const groups = new Map<string, PlanGroup>();
  for (const task of tasks) {
    const key = task.milestone === null ? OTHER : `milestone:${task.milestone}`;
    const group = groups.get(key) ?? { key, name: task.milestone, tasks: [], done: 0, total: 0 };
    groups.set(key, group);
    group.tasks.push(task);
    if (task.outcome === 'do_it_yourself') continue;
    group.total += 1;
    if (task.job?.state === 'done') group.done += 1;
  }
  const other = groups.get(OTHER);
  groups.delete(OTHER);
  return other ? [...groups.values(), other] : [...groups.values()];
}
