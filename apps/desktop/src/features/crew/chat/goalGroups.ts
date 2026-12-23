// The goals column in three groups (進行中, 等待中, 已完成) and the parts of each goal's strip.
import type { CrewGoal, CrewGoalWaitReason, CrewTask } from '@/ipc/types';
import { triedAgainAt } from '../model/goalWait';
import { isSetAside } from '../model/landing';

export type GoalGroup = 'running' | 'waiting' | 'done';

export const GOAL_GROUPS: readonly GoalGroup[] = ['running', 'waiting', 'done'];

/**
 * A goal's tasks by what they need, in the order of its strip: the closed ones first, by what their
 * work came to (in the work branch, merged and not accepted there yet, closed without merging).
 */
export const PARTS = [
  'landed',
  'merged',
  'unmerged',
  'working',
  'forLead',
  'needsYou',
  'waiting',
] as const;
export type Part = (typeof PARTS)[number];

/** Newest first, as they came; an archived goal is out of the column. */
export function shownGoals(goals: readonly CrewGoal[] | undefined): readonly CrewGoal[] {
  return (goals ?? []).filter((goal) => goal.isArchived !== true);
}

/** How many of each goal's open tasks wait for the person. */
export function yourTasksByGoal(tasks: readonly CrewTask[]): ReadonlyMap<string, number> {
  const counts = new Map<string, number>();
  for (const task of tasks) {
    if (task.next !== 'you' || task.state === 'closed') continue;
    counts.set(task.goal, (counts.get(task.goal) ?? 0) + 1);
  }
  return counts;
}

/**
 * The goal's tasks by part, each once. Its `needsYou` counts every thing that waits for the person,
 * tasks or not (a merge to agree to, a lineup, a question of 駕駛員's), so `yours` says how many tasks
 * do. Its `unlanded` counts open tasks that are done too, which are 駕駛員's or the person's here.
 */
export function taskParts(goal: CrewGoal, yours: number): Readonly<Record<Part, number>> {
  const { closed, landed, unmerged, working, forLead, waiting } = goal.counts;
  return {
    landed,
    merged: Math.max(0, closed - landed - unmerged),
    unmerged,
    working,
    forLead,
    needsYou: yours,
    waiting,
  };
}

/**
 * Its work is where it goes and nothing of it is left, whether its lead's program has ended yet or
 * not. `isHandedIn`: the project hands finished work in to its own queue, so no goal of it lands.
 */
export function isDelivered(goal: CrewGoal, isHandedIn: boolean): boolean {
  // Anything under way, and anything that waits for someone, a task or not.
  const { needsYou, working, waiting, forLead, closed } = goal.counts;
  const isClear = needsYou + working + waiting + forLead === 0;
  // Where nothing lands, the last task closing is the end of it.
  return isClear && (isHandedIn ? closed > 0 : goal.landing?.state === 'landed');
}

export function groupOf(goal: CrewGoal, isHandedIn: boolean): GoalGroup {
  if (goal.state === 'waiting' || goal.menuSince !== undefined) return 'waiting';
  const isIdle = goal.state === 'idle' || goal.chat === undefined;
  return isIdle && isDelivered(goal, isHandedIn) ? 'done' : 'running';
}

/** Waits for 駕駛員 that no time and no other goal ends, as the phone counts them (`view/goal.rs`). */
const NEEDS_YOU: ReadonlySet<CrewGoalWaitReason> = new Set([
  'no_lead',
  'signed_out',
  'needs_authorization',
  'held',
  'folder_not_shared',
  'claude_not_ready',
  'unavailable',
]);

function leadNeedsYou({ state, waiting }: CrewGoal): boolean {
  if (state !== 'waiting' || !waiting) return false;
  if (waiting.wider !== undefined) return true;
  return NEEDS_YOU.has(waiting.reason) && triedAgainAt(waiting) === undefined;
}

/** Only the person moves it on: 駕駛員 cannot start, or what its line says in amber (`useGoalWords`). */
export function asksYou(goal: CrewGoal): boolean {
  return (
    leadNeedsYou(goal) ||
    goal.menuSince !== undefined ||
    goal.counts.needsYou > 0 ||
    (goal.landing?.state === 'blocked' && !isSetAside(goal.landing)) ||
    goal.newsWaits === true
  );
}

export function groupGoals(
  goals: readonly CrewGoal[],
  isHandedIn: boolean,
): Record<GoalGroup, CrewGoal[]> {
  const groups: Record<GoalGroup, CrewGoal[]> = { running: [], waiting: [], done: [] };
  for (const goal of goals) groups[groupOf(goal, isHandedIn)].push(goal);
  return groups;
}

/** Where the middle's content stands in the column, for the way it moves in. */
export function goalOrder(
  key: string,
  goals: readonly CrewGoal[],
  isHandedIn: boolean,
): number | null {
  if (key === 'new') return -1;
  const groups = groupGoals(goals, isHandedIn);
  const at = GOAL_GROUPS.flatMap((group) => groups[group]).findIndex((goal) => goal.id === key);
  return at < 0 ? null : at;
}
