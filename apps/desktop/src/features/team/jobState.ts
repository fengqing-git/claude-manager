import type { InstanceId, TeamJob, TeamJobState } from '@/ipc/types';

/** The helper is busy on it: what the "helping" badge counts. */
export function isWorking(state: TeamJobState): boolean {
  return state === 'starting' || state === 'working' || state === 'pausing';
}

/** Nothing more happens to it, unless the leader asks a follow-up question. */
export function isFinished(state: TeamJobState): boolean {
  return state === 'done' || state === 'failed' || state === 'cancelled';
}

// What the daemon accepts in each state; anything else it refuses with `invalid_request`.
export const canPause = (state: TeamJobState) => state === 'starting' || state === 'working';
export const canResume = (state: TeamJobState) => state === 'paused';

/**
 * How long the latest run took, or has taken so far: a reply starts a new run, and cleaning up
 * afterwards changes nothing. Tasks from before runs were timed fall back to their own times.
 */
export function elapsedMs(job: TeamJob, now: number): number {
  const start = Date.parse(job.runStartedAt ?? job.createdAt);
  const end = isWorking(job.state) ? now : Date.parse(job.runEndedAt ?? job.updatedAt);
  return Math.max(0, end - start);
}

/** Tasks `helper` is busy on, newest first, as the list comes. */
export function jobsHelpedBy(jobs: readonly TeamJob[], helper: InstanceId): TeamJob[] {
  return jobs.filter((job) => job.helper === helper && isWorking(job.state));
}
