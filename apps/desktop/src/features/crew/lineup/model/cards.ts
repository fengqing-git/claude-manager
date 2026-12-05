// What a member card shows: how it stands, how many of its seats are taken, its one line. No React
// and no words here.
import type {
  ClaudeEngine,
  CrewGoal,
  CrewMember,
  CrewProblem,
  CrewTask,
  CrewWorker,
} from '@/ipc/types';
import { stillAhead } from '../../model/words';
import { isAccount, workerKey } from '../../model/workers';

export type CardState = 'ready' | 'working' | 'resting' | 'unavailable' | 'held' | 'unknown';

/** Its one line, as data. */
export type CardLine =
  | { kind: 'ready' | 'unknown' }
  /** What it does now: the first title, and how many more. */
  | { kind: 'doing'; title: string; more: number }
  /** A task of it waits for the person's answer. */
  | { kind: 'asking' }
  | { kind: 'resting'; until?: string }
  | { kind: 'held'; running: number }
  | { kind: 'problem'; problem: CrewProblem | 'gone' };

export interface CardLook {
  state: CardState;
  running: number;
  seats: number;
  line: CardLine;
  /** Tasks that wait until it can work again. */
  waiting: number;
}

/** The goals a lead card has under way in this project, longest first. */
function ledBy(member: CrewMember, goals: readonly CrewGoal[]): CrewGoal[] {
  const key = workerKey(member.worker);
  return goals
    .filter(
      (goal) =>
        !goal.isArchived &&
        (goal.state === 'running' || goal.state === 'starting') &&
        goal.lead !== undefined &&
        workerKey(goal.lead.worker) === key,
    )
    .toSorted((a, b) => a.createdAt.localeCompare(b.createdAt));
}

/** What the card does now, in the order it started. */
export function doingOf(
  member: CrewMember,
  tasks: readonly CrewTask[],
  goals: readonly CrewGoal[],
): { id: string; title: string }[] {
  const working = tasks
    .filter((task) => task.member === member.id && task.state === 'working')
    .toSorted((a, b) => (a.startedAt ?? a.createdAt).localeCompare(b.startedAt ?? b.createdAt));
  return member.isLead ? [...ledBy(member, goals), ...working] : working;
}

export function lookOf({
  member,
  worker,
  tasks,
  goals,
  now,
}: {
  member: CrewMember;
  /** `undefined` while not read, `null` once it is known to be gone. */
  worker: CrewWorker | null | undefined;
  tasks: readonly CrewTask[];
  goals: readonly CrewGoal[];
  now: number;
}): CardLook {
  const doing = doingOf(member, tasks, goals);
  const mine = tasks.filter((task) => task.member === member.id);
  const base = {
    running: doing.length,
    seats: member.seats,
    waiting: mine.filter((task) => task.state === 'waiting' && task.wait?.reason === 'resting')
      .length,
  };
  if (member.isHeld) {
    return { ...base, state: 'held', line: { kind: 'held', running: doing.length } };
  }
  if (worker === undefined) return { ...base, state: 'unknown', line: { kind: 'unknown' } };
  if (worker === null) {
    return { ...base, state: 'unavailable', line: { kind: 'problem', problem: 'gone' } };
  }
  if (worker.state === 'unavailable') {
    const problem = worker.problem ?? 'cannot_start';
    return { ...base, state: 'unavailable', line: { kind: 'problem', problem } };
  }
  if (worker.state === 'resting') {
    const until = stillAhead(worker.until, now);
    return { ...base, state: 'resting', line: { kind: 'resting', ...(until ? { until } : {}) } };
  }
  const state: CardState = doing.length > 0 ? 'working' : 'ready';
  if (mine.some((task) => task.state === 'asking' && task.next === 'you')) {
    return { ...base, state, line: { kind: 'asking' } };
  }
  const [first] = doing;
  if (first) {
    return {
      ...base,
      state,
      line: { kind: 'doing', title: first.title, more: doing.length - 1 },
    };
  }
  return { ...base, state, line: { kind: 'ready' } };
}

/**
 * Whether a sign-in nearly full keeps new work from this card until its window resets or the
 * person says to start anyway; `worker` as the daemon sends it, `engine` the card's.
 */
export function holdsNewStarts(
  worker: CrewWorker | null | undefined,
  engine: ClaudeEngine,
): boolean {
  const signIn = engine === 'desktop' && worker?.desktop ? worker.desktop : worker;
  return signIn?.holdsNewStarts === true;
}

/** Whether a usage limit, which may be over sooner than it said, is all that holds it. */
export function canTryNow(worker: CrewWorker | null | undefined): boolean {
  return worker?.state === 'resting';
}

/** Who a new card starts with: someone free who has no card here yet, else the first lead. */
export function firstWorker(
  workers: readonly CrewWorker[],
  members: readonly CrewMember[],
): CrewWorker | undefined {
  const used = new Set(members.map((member) => workerKey(member.worker)));
  const isFree = (worker: CrewWorker) => worker.state === 'ready' || worker.state === 'working';
  const lead = members.find((member) => member.isLead);
  return (
    workers.find((worker) => isFree(worker) && !used.has(workerKey(worker.worker))) ??
    workers.find((worker) => lead && workerKey(worker.worker) === workerKey(lead.worker)) ??
    workers.find(isFree) ??
    workers[0]
  );
}

/** A lead is an account; a card is taken out only while it does nothing. */
export function canLead(member: Pick<CrewMember, 'worker'>): boolean {
  return isAccount(member.worker);
}
