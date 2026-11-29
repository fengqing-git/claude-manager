import type {
  HostAgent,
  TeamEligibility,
  TeamJob,
  TeamJobState,
  TeamPriority,
  TeamQuestion,
  TeamWorkerKind,
} from '@/ipc/types';
import { agentKey, collaboratorKey } from '../collaborator';

/** Most pressing first: the order the queue runs in. */
export const PRIORITIES: readonly TeamPriority[] = ['urgent', 'high', 'normal', 'low'];

/** What eligibility calls any helper account, beside the kinds of agents on this computer. */
export const ACCOUNT_KIND: TeamWorkerKind = 'account';

/** Eligibility with every list present; all empty is anyone the main account lists. */
export interface Eligible {
  accounts: string[];
  agents: string[];
  kinds: TeamWorkerKind[];
}

export const ANYONE: Eligible = { accounts: [], agents: [], kinds: [] };

export const priorityOf = (job: Pick<TeamJob, 'priority'>): TeamPriority => job.priority;

export const priorityRank = (priority: TeamPriority): number => PRIORITIES.indexOf(priority);

export function eligibilityOf(job: Pick<TeamJob, 'eligibility'>): Eligible {
  return normalized(job.eligibility);
}

export function normalized(eligibility: TeamEligibility | undefined): Eligible {
  return {
    accounts: eligibility?.accounts ?? [],
    agents: eligibility?.agents ?? [],
    kinds: eligibility?.kinds ?? [],
  };
}

export const isOpenToAnyone = (eligibility: Eligible): boolean =>
  eligibility.accounts.length === 0 &&
  eligibility.agents.length === 0 &&
  eligibility.kinds.length === 0;

/** Waiting for a worker to take it: new, or sent back. */
export const isWaiting = (state: TeamJobState): boolean =>
  state === 'queued' || state === 'changes_requested';

/** A question for the main account waits this long before the person is asked to step in. */
export const LATE_ANSWER_MS = 30 * 60_000;

/** A question for the main account that has waited long enough for the person to answer it. */
export const isLateAnswer = (question: TeamQuestion, now: number): boolean =>
  question.to === 'main' && now - Date.parse(question.askedAt) > LATE_ANSWER_MS;

/**
 * A wait reason this app does not know yet: a type error while it is unhandled, loud while
 * developing, and nothing said in a build that meets a newer daemon.
 */
export function unknownWaitReason(reason: never): null {
  if (import.meta.env.DEV) throw new Error(`No words for the wait reason ${String(reason)}`);
  return null;
}

/** The round it is on: one more than the times it was sent back. */
export const roundOf = (job: Pick<TeamJob, 'round'>): number => (job.round ?? 0) + 1;

export const dependenciesOf = (job: Pick<TeamJob, 'dependsOn'>): readonly string[] =>
  job.dependsOn ?? [];

/** Whether someone is on it, or still is for a task sent back. */
export const hasWorker = (job: Pick<TeamJob, 'helper' | 'agent'>): boolean =>
  Boolean(job.helper || job.agent);

/**
 * Whether the person may hand a task to someone else (`team.reassign`): it has a worker and
 * waits, paused or failed; the next one goes on in its worktree, branch and conversation.
 */
export const isReassignable = (job: Pick<TeamJob, 'state' | 'helper' | 'agent'>): boolean =>
  hasWorker(job) && (isWaiting(job.state) || job.state === 'paused' || job.state === 'failed');

/**
 * 「T-0012」: the number the main account's tasks count up by. Only for finding a task by what
 * Claude calls it; the person never sees it.
 */
export function taskNumber(job: Pick<TeamJob, 'number' | 'id'>): string {
  return job.number > 0 ? `T-${String(job.number).padStart(4, '0')}` : job.id;
}

const age = (job: TeamJob) => Date.parse(job.createdAt);

/** The queue's order: priority, then the place it was put in, then the oldest first. */
export function compareQueue(a: TeamJob, b: TeamJob): number {
  return (
    priorityRank(priorityOf(a)) - priorityRank(priorityOf(b)) || a.rank - b.rank || age(a) - age(b)
  );
}

/** The tasks it still waits on, as the daemon says, else those of its own not accepted yet. */
export function blockersOf(job: TeamJob, all: ReadonlyMap<string, TeamJob>): TeamJob[] {
  // What will not be accepted no longer holds it up: it is stuck, and says so elsewhere.
  if (job.waiting?.reason === 'dependency_dropped') return [];
  const ids =
    job.waiting?.reason === 'dependencies' && job.waiting.jobs
      ? job.waiting.jobs
      : dependenciesOf(job).filter((id) => all.get(id)?.state !== 'done');
  return ids.map((id) => all.get(id)).filter((other): other is TeamJob => other !== undefined);
}

/** The project a task belongs to: its folder, else the repository its worktree sits in. */
export function projectOf(job: Pick<TeamJob, 'folder' | 'worktree'>): string | null {
  if (job.folder) return job.folder;
  const at = job.worktree.indexOf('/.claude/worktrees/');
  return at > 0 ? job.worktree.slice(0, at) : null;
}

export function folderName(path: string): string {
  return path.split(/[\\/]/).filter(Boolean).at(-1) ?? path;
}

/** The kind eligibility knows an agent by. */
export const kindOfAgent = (agent: Pick<HostAgent, 'kind'>): TeamWorkerKind => agent.kind;

/**
 * Whether a collaborator (`collaboratorKey`) works on the task or may take it: named in its
 * eligibility, or of a kind it names. Open-to-anyone tasks belong to no one in particular.
 */
export function involves(
  job: TeamJob,
  key: string,
  agents: readonly HostAgent[] | undefined,
): boolean {
  if (hasWorker(job) && collaboratorKey(job) === key) return true;
  const eligibility = eligibilityOf(job);
  if (eligibility.accounts.includes(key)) return true;
  if (eligibility.agents.some((agent) => agentKey(agent) === key)) return true;
  if (eligibility.kinds.length === 0) return false;
  if (!key.startsWith('agent:')) return eligibility.kinds.includes(ACCOUNT_KIND);
  const agent = agents?.find((candidate) => agentKey(candidate.id) === key);
  return agent !== undefined && eligibility.kinds.includes(kindOfAgent(agent));
}

/** Everyone a task names in its eligibility, accounts first. */
export function eligibleKeys(eligibility: Eligible): string[] {
  return [...eligibility.accounts, ...eligibility.agents.map(agentKey)];
}

export interface QueuePlace {
  priority: TeamPriority;
  /** The task it now comes right before, when that one shares its priority. */
  before: string | undefined;
  /** Its place in the queue afterwards, from 1. */
  position: number;
}

/**
 * Where a task moved to gap `target` of the list's queue lands, among its own main account's
 * tasks. It keeps its priority while it stays among its own level or between the levels around
 * it; moved in among another level, it takes that one. Null when it would not move at all.
 */
export function placeInQueue(
  queue: readonly TeamJob[],
  id: string,
  target: number,
): QueuePlace | null {
  const from = queue.findIndex((job) => job.id === id);
  const moved = queue[from];
  if (!moved) return null;
  const mine = (job: TeamJob) => job.leader === moved.leader;
  const at = target > from ? target - 1 : target;
  const rest = queue.filter((job) => job.id !== id);
  const above = rest.slice(0, at).filter(mine).at(-1);
  const below = rest.slice(at).find(mine);
  const wasAbove = queue.slice(0, from).filter(mine).at(-1);
  const wasBelow = queue.slice(from + 1).find(mine);
  if (above?.id === wasAbove?.id && below?.id === wasBelow?.id) return null;
  const own = priorityRank(priorityOf(moved));
  const top = above ? priorityRank(priorityOf(above)) : -1;
  const bottom = below ? priorityRank(priorityOf(below)) : PRIORITIES.length;
  const priority = PRIORITIES[Math.min(Math.max(own, top), bottom)] ?? priorityOf(moved);
  return {
    priority,
    before: below && priorityOf(below) === priority ? below.id : undefined,
    position: rest.slice(0, at).filter(mine).length + 1,
  };
}

/** The gap one step up or down from where a task is, past its own main account's next task. */
export function stepTarget(
  queue: readonly TeamJob[],
  id: string,
  direction: -1 | 1,
): number | null {
  const from = queue.findIndex((job) => job.id === id);
  const moved = queue[from];
  if (!moved) return null;
  const mine = (job: TeamJob) => job.leader === moved.leader;
  if (direction < 0) {
    const index = queue.slice(0, from).findLastIndex(mine);
    return index < 0 ? null : index;
  }
  const after = queue.slice(from + 1).findIndex(mine);
  return after < 0 ? null : from + 1 + after + 1;
}

/**
 * The list as it will be once the daemon has moved `id`: its priority, and a rank between its
 * new neighbors', so the row lands where it was dropped before the answer comes.
 */
export function movedLocally(
  jobs: readonly TeamJob[],
  id: string,
  priority: TeamPriority,
  before: string | undefined,
): TeamJob[] {
  const moved = jobs.find((job) => job.id === id);
  if (!moved) return [...jobs];
  const band = jobs
    .filter(
      (job) =>
        job.id !== id &&
        job.leader === moved.leader &&
        isWaiting(job.state) &&
        priorityOf(job) === priority,
    )
    .sort(compareQueue);
  const at = before ? band.findIndex((job) => job.id === before) : -1;
  const next = band[at];
  const previous = band[at - 1];
  const rank =
    at < 0 || !next
      ? (band.at(-1)?.rank ?? moved.rank) + 1024
      : previous
        ? (previous.rank + next.rank) / 2
        : next.rank - 1024;
  return jobs.map((job) => (job.id === id ? { ...job, priority, rank } : job));
}
