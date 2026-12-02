// The goals column in three groups (進行中, 等待中, 已完成) and the parts of each goal's strip.
import type { CrewGoal } from '@/ipc/types';

export type GoalGroup = 'running' | 'waiting' | 'done';

export const GOAL_GROUPS: readonly GoalGroup[] = ['running', 'waiting', 'done'];

/** A goal's tasks by what they need, in the order of its strip. */
export const PARTS = ['closed', 'working', 'forLead', 'needsYou', 'waiting'] as const;
export type Part = (typeof PARTS)[number];

/** Newest first, as they came; an archived goal is out of the column. */
export function shownGoals(goals: readonly CrewGoal[] | undefined): readonly CrewGoal[] {
  return (goals ?? []).filter((goal) => goal.isArchived !== true);
}

export function openTasksOf(goal: CrewGoal): number {
  const { needsYou, working, waiting, forLead } = goal.counts;
  return needsYou + working + waiting + forLead;
}

export function groupOf(goal: CrewGoal): GoalGroup {
  if (goal.state === 'waiting' || goal.menuSince !== undefined) return 'waiting';
  const isIdle = goal.state === 'idle' || goal.chat === undefined;
  if (isIdle && openTasksOf(goal) === 0 && goal.landing?.state === 'landed') return 'done';
  return 'running';
}

export function groupGoals(goals: readonly CrewGoal[]): Record<GoalGroup, CrewGoal[]> {
  const groups: Record<GoalGroup, CrewGoal[]> = { running: [], waiting: [], done: [] };
  for (const goal of goals) groups[groupOf(goal)].push(goal);
  return groups;
}

/** Where the middle's content stands in the column, for the way it moves in. */
export function goalOrder(key: string, goals: readonly CrewGoal[]): number | null {
  if (key === 'new') return -1;
  const groups = groupGoals(goals);
  const at = GOAL_GROUPS.flatMap((group) => groups[group]).findIndex((goal) => goal.id === key);
  return at < 0 ? null : at;
}
