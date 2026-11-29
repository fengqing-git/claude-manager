// Members as one key each, the way `teams.workers`, the address (`who=`) and the board name them.
import type { TeamJob, TeamMemberRef, TeamWorkerState, TeamWorkerView } from '@/ipc/types';

export type WorkerKey = `account:${string}` | `agent:${string}`;

export function workerKey(worker: TeamMemberRef): WorkerKey {
  return 'account' in worker ? `account:${worker.account}` : `agent:${worker.agent}`;
}

/** The member a task is with now; null before it was given to anyone. */
export function jobWorkerKey(job: Pick<TeamJob, 'helper' | 'agent'>): WorkerKey | null {
  if (job.helper) return `account:${job.helper}`;
  if (job.agent) return `agent:${job.agent}`;
  return null;
}

const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;
const AGENT_ID = /^[a-z0-9_-]{1,64}$/i;

/**
 * A member named in the address: `account:<uuid>`, `agent:<id>`, or a bare account id as the
 * old 協作 page wrote it. Anything else names nobody.
 */
export function parseWorkerKey(value: unknown): WorkerKey | null {
  if (typeof value !== 'string') return null;
  if (UUID.test(value)) return `account:${value.toLowerCase()}`;
  const [kind, id = ''] = value.split(/:(.*)/s);
  if (kind === 'account' && UUID.test(id)) return `account:${id.toLowerCase()}`;
  if (kind === 'agent' && AGENT_ID.test(id)) return `agent:${id}`;
  return null;
}

export function refOfKey(key: WorkerKey): TeamMemberRef {
  return key.startsWith('account:')
    ? { account: key.slice('account:'.length) }
    : { agent: key.slice('agent:'.length) };
}

/** States a face shows a ring for, and its tone. */
export type WorkerTone = 'working' | 'waiting' | 'lead' | 'problem' | 'idle';

export function workerTone(state: TeamWorkerState, isLeading = false): WorkerTone {
  if (isLeading) return 'lead';
  switch (state) {
    case 'working':
      return 'working';
    case 'five_hour_limit':
    case 'nearly_full':
    case 'resting':
    case 'held':
      return 'waiting';
    case 'weekly_limit':
    case 'signed_out':
    case 'unavailable':
      return 'problem';
    default:
      return 'idle';
  }
}

export function viewOf(
  views: readonly TeamWorkerView[] | undefined,
  key: WorkerKey | null,
): TeamWorkerView | undefined {
  return key ? views?.find((view) => workerKey(view.worker) === key) : undefined;
}
