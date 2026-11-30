// The goals column in three groups (進行中, 等待中, 已完成): where each goal goes, and how many of
// its tasks stand each way, for its line and its progress strip.
import { isQuotaWait } from '@/features/team/quotaModel';
import type { TeamGoal, TeamJob } from '@/ipc/types';
import type { OpenCards } from '../dispatch/cards';
import { type GoalProgress, goalJobs, goalProgress, type SegmentTone } from '../model/goals';

export type GoalGroup = 'running' | 'waiting' | 'done';

export const GOAL_GROUPS: readonly GoalGroup[] = ['running', 'waiting', 'done'];

export type ToneCounts = Record<SegmentTone, number>;

export interface GoalEntry {
  goal: TeamGoal;
  progress: GoalProgress;
  group: GoalGroup;
  counts: ToneCounts;
  /** The task that waits longest for a member's usage, when tasks wait for one. */
  quotaWait: TeamJob | null;
}

/** The order of a progress strip and of the words that read it out. */
export const TONE_ORDER: readonly SegmentTone[] = ['done', 'active', 'waiting', 'failed', 'todo'];

export function toneCounts(segments: readonly SegmentTone[]): ToneCounts {
  const counts: ToneCounts = { done: 0, active: 0, waiting: 0, failed: 0, todo: 0 };
  for (const tone of segments) counts[tone] += 1;
  return counts;
}

/**
 * 已完成 once every task is done; 等待中 while 監工 waits for a lead or its terminal is held by a
 * menu, or nothing of the goal moves and something of it waits (for usage, the person, a
 * resume); 進行中 otherwise.
 */
export function groupOf(goal: TeamGoal, progress: GoalProgress, counts: ToneCounts): GoalGroup {
  if (goal.state === 'waiting_lead' || goal.menuSince !== undefined) return 'waiting';
  if (progress.standing.kind === 'done') return 'done';
  const open = progress.total - counts.done - counts.failed;
  if (open > 0 && counts.active === 0 && counts.waiting > 0) return 'waiting';
  return 'running';
}

function earliestQuotaWait(jobs: readonly TeamJob[]): TeamJob | null {
  const waits = jobs.filter(isQuotaWait);
  const timed = waits
    .filter((job) => job.waiting?.until !== undefined)
    .sort((first, second) =>
      (first.waiting?.until ?? '').localeCompare(second.waiting?.until ?? ''),
    );
  return timed[0] ?? waits[0] ?? null;
}

/** `open`: the team's open suggestion cards (`dispatch/cards.ts`). */
export function goalEntry(goal: TeamGoal, jobs: readonly TeamJob[], open?: OpenCards): GoalEntry {
  const progress = goalProgress(goal, jobs, open);
  const counts = toneCounts(progress.segments);
  return {
    goal,
    progress,
    group: groupOf(goal, progress, counts),
    counts,
    quotaWait: earliestQuotaWait(goalJobs(goal.id, jobs)),
  };
}

/** The goals in their groups, each group in the order the goals were given. */
export function groupGoals(
  goals: readonly TeamGoal[],
  jobs: readonly TeamJob[],
  open?: OpenCards,
): Record<GoalGroup, GoalEntry[]> {
  const groups: Record<GoalGroup, GoalEntry[]> = { running: [], waiting: [], done: [] };
  for (const goal of goals) {
    const entry = goalEntry(goal, jobs, open);
    groups[entry.group].push(entry);
  }
  return groups;
}

/** The strip's segments: one a task while they fit, else one a tone as wide as its count. */
export function stripSegments(
  segments: readonly SegmentTone[],
  most = 16,
): { tone: SegmentTone; weight: number }[] {
  if (segments.length <= most) return segments.map((tone) => ({ tone, weight: 1 }));
  const counts = toneCounts(segments);
  return TONE_ORDER.filter((tone) => counts[tone] > 0).map((tone) => ({
    tone,
    weight: counts[tone],
  }));
}
