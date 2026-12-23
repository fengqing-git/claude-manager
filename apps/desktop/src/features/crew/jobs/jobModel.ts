import type { CrewJob } from '@/ipc/types';

export type JobOutcome = 'running' | 'ended' | 'stopped' | 'failed' | 'lost';

export function jobOutcome({ state, isStopped, exitCode }: CrewJob): JobOutcome {
  if (state !== 'exited') return state;
  if (isStopped) return 'stopped';
  return exitCode === undefined || exitCode === 0 ? 'ended' : 'failed';
}

/** Those running first, newest first; then those over, the latest end first. */
export function sortJobs(jobs: readonly CrewJob[]): CrewJob[] {
  const at = (job: CrewJob) => Date.parse(job.endedAt ?? job.startedAt);
  return [...jobs].sort(
    (a, b) => Number(b.state === 'running') - Number(a.state === 'running') || at(b) - at(a),
  );
}

/**
 * Its process, while that may still run: once it exited, the number may already name another.
 */
export function jobProcess({ state, pid }: CrewJob): number | null {
  return state === 'exited' ? null : (pid ?? null);
}

/** How long it has run, or ran; null when its end was never seen. */
export function jobLength({ state, startedAt, endedAt }: CrewJob, now: number): number | null {
  if (state === 'running') return now - Date.parse(startedAt);
  return endedAt ? Date.parse(endedAt) - Date.parse(startedAt) : null;
}
