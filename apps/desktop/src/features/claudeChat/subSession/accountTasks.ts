// Each account's limit of Claude's own work at once (its 「同時進行的任務」 setting) and the
// delegated tasks it has running, as the daemon's lists last read them: what a sub-session start
// is checked against. An account not read yet is automatic, with no delegated task running.
import type { InstanceView, TeamJob, TeamJobState } from '@/ipc/types';

export interface AccountTasks {
  /** The limit the person set; null for automatic. */
  limit: number | null;
  /** Delegated tasks running that the account hands out or works on for another. */
  delegated: number;
}

/** A task holds a place while it runs, a pausing one still finishing its step; not once paused. */
const RUNNING: ReadonlySet<TeamJobState> = new Set(['starting', 'working', 'pausing']);
const AUTOMATIC: AccountTasks = { limit: null, delegated: 0 };

const known = new Map<number, AccountTasks>();

export function setAccountTasks(slot: number, tasks: AccountTasks | null): void {
  if (tasks === null) known.delete(slot);
  else known.set(slot, tasks);
}

/** Notes every account's limit and running tasks from one reading of the lists. */
export function noteAccountTasks(
  views: readonly InstanceView[],
  jobs: readonly TeamJob[] | undefined,
): void {
  const running = (jobs ?? []).filter((job) => RUNNING.has(job.state));
  known.clear();
  for (const { instance } of views) {
    const delegated = running.filter(
      (job) => job.leader === instance.id || job.helper === instance.id,
    ).length;
    known.set(instance.slot, { limit: instance.taskLimit ?? null, delegated });
  }
}

export function accountTasksOf(slot: number): AccountTasks {
  return known.get(slot) ?? AUTOMATIC;
}
