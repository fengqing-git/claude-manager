// A goal's progress in the goals column: one segment per task, and a word for where it stands.

import { isQuotaWait } from '@/features/team/quotaModel';
import type { TeamGoal, TeamJob, TeamJobState } from '@/ipc/types';
import { isOnOpenCard, type OpenCards } from '../dispatch/cards';
import { isRunning } from './teamJobs';

export type SegmentTone = 'done' | 'active' | 'waiting' | 'failed' | 'todo';

export type GoalStanding =
  | { kind: 'empty' }
  | { kind: 'running' }
  | { kind: 'quotaWait'; until?: string }
  | { kind: 'waitingLead'; until?: string }
  /** The server paused the chat engine. */
  | { kind: 'enginePaused' }
  /** The lead could not be given the goal's folder. */
  | { kind: 'folderNotShared' }
  /** The lead's Claude Code did not get ready in time (a folder trust prompt, a slow start). */
  | { kind: 'notReady' }
  | { kind: 'needsYou' }
  /** A task waits on the person's suggestion card. */
  | { kind: 'decide' }
  | { kind: 'review' }
  | { kind: 'done' };

export interface GoalProgress {
  done: number;
  total: number;
  segments: SegmentTone[];
  standing: GoalStanding;
  /** The roles its tasks went to, most recent first, each once. */
  roles: string[];
}

const ACTIVE: ReadonlySet<TeamJobState> = new Set([
  'starting',
  'working',
  'pausing',
  'review',
  'waiting_answer',
  'changes_requested',
]);

function toneOf(job: TeamJob, open: OpenCards): SegmentTone {
  if (job.state === 'done') return 'done';
  if (job.state === 'failed') return 'failed';
  const asksYou =
    (job.state === 'waiting_answer' && job.question?.to === 'owner') || isOnOpenCard(job, open);
  if (isQuotaWait(job) || job.state === 'paused' || asksYou) return 'waiting';
  if (ACTIVE.has(job.state)) return 'active';
  return 'todo';
}

export function goalJobs(goal: string, jobs: readonly TeamJob[]): TeamJob[] {
  return jobs
    .filter((job) => job.place?.goal === goal && job.state !== 'cancelled')
    .sort((first, second) => first.createdAt.localeCompare(second.createdAt));
}

/** `open`: the team's open suggestion cards; a task on a card put aside just waits. */
export function goalProgress(
  goal: TeamGoal,
  jobs: readonly TeamJob[],
  open?: OpenCards,
): GoalProgress {
  const mine = goalJobs(goal.id, jobs);
  const segments = mine
    .map((job) => toneOf(job, open))
    .sort((first, second) => RANK[first] - RANK[second]);
  const done = mine.filter((job) => job.state === 'done').length;
  const roles: string[] = [];
  for (const job of [...mine].reverse()) {
    const role = job.place?.role;
    if (role && !roles.includes(role)) roles.push(role);
  }
  return { done, total: mine.length, segments, standing: standingOf(goal, mine, open), roles };
}

const RANK: Readonly<Record<SegmentTone, number>> = {
  done: 0,
  active: 1,
  waiting: 2,
  failed: 3,
  todo: 4,
};

function standingOf(goal: TeamGoal, mine: readonly TeamJob[], open: OpenCards): GoalStanding {
  if (goal.state === 'waiting_lead') {
    if (goal.waiting?.cause === 'engine_paused') return { kind: 'enginePaused' };
    if (goal.waiting?.cause === 'folder_not_shared') return { kind: 'folderNotShared' };
    if (goal.waiting?.cause === 'claude_not_ready') return { kind: 'notReady' };
    return { kind: 'waitingLead', until: goal.waiting?.until };
  }
  if (mine.length === 0) return goal.state === 'idle' ? { kind: 'empty' } : { kind: 'running' };
  if (mine.every((job) => job.state === 'done')) return { kind: 'done' };
  if (mine.some((job) => job.state === 'waiting_answer' && job.question?.to === 'owner')) {
    return { kind: 'needsYou' };
  }
  if (mine.some((job) => isOnOpenCard(job, open))) return { kind: 'decide' };
  if (mine.some((job) => isRunning(job.state))) return { kind: 'running' };
  const waits = mine.filter(isQuotaWait);
  if (waits.length > 0) {
    const until = waits
      .map((job) => job.waiting?.until)
      .filter((at): at is string => at !== undefined)
      .sort()[0];
    return { kind: 'quotaWait', until };
  }
  if (mine.some((job) => job.state === 'review')) return { kind: 'review' };
  return { kind: 'running' };
}

/** Goals the column lists: the unarchived ones, newest first. */
export function shownGoals(goals: readonly TeamGoal[] | undefined): TeamGoal[] {
  return (goals ?? [])
    .filter((goal) => goal.isArchived !== true)
    .sort((first, second) => second.createdAt.localeCompare(first.createdAt));
}
