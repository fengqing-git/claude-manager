// One account or agent, whatever cards it has.
import type { CrewMember, CrewWorker, TeamMemberRef } from '@/ipc/types';

/** `account:<uuid>` or `agent:<id>`. */
export function workerKey(worker: TeamMemberRef): string {
  return 'account' in worker ? `account:${worker.account}` : `agent:${worker.agent}`;
}

export function isAccount(worker: TeamMemberRef): worker is { account: string } {
  return 'account' in worker;
}

/** The worker as it is now; `undefined` while not read, `null` once it is known to be gone. */
export function workerOf(
  workers: readonly CrewWorker[] | undefined,
  worker: TeamMemberRef,
): CrewWorker | null | undefined {
  if (!workers) return undefined;
  const key = workerKey(worker);
  return workers.find((each) => workerKey(each.worker) === key) ?? null;
}

/** Tasks of `member`'s own that run now: a worker may have several cards. */
export function runningOf(
  member: CrewMember,
  tasks: readonly { member?: string; state: string }[],
): number {
  return tasks.filter((task) => task.member === member.id && task.state === 'working').length;
}
