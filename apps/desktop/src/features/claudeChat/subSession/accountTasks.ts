// Each account's limit of Claude's own work at once (its 「同時進行的任務」 setting) and the 協作
// tasks it has running, as the daemon's lists last read them: what a sub-session start is checked
// against. An account not read yet is automatic, with no task running.
import type { CrewWorker, InstanceView } from '@/ipc/types';

export interface AccountTasks {
  /** The limit the person set; null for automatic. */
  limit: number | null;
  /** 協作 tasks that run in the account. */
  crew: number;
}

const AUTOMATIC: AccountTasks = { limit: null, crew: 0 };

const known = new Map<number, AccountTasks>();

export function setAccountTasks(slot: number, tasks: AccountTasks | null): void {
  if (tasks === null) known.delete(slot);
  else known.set(slot, tasks);
}

/** Notes every account's limit and running tasks from one reading of the lists. */
export function noteAccountTasks(
  views: readonly InstanceView[],
  workers: readonly CrewWorker[] | undefined,
): void {
  known.clear();
  for (const { instance } of views) {
    const worker = workers?.find(
      (each) => 'account' in each.worker && each.worker.account === instance.id,
    );
    known.set(instance.slot, {
      limit: instance.taskLimit ?? null,
      crew: worker?.running.length ?? 0,
    });
  }
}

export function accountTasksOf(slot: number): AccountTasks {
  return known.get(slot) ?? AUTOMATIC;
}
