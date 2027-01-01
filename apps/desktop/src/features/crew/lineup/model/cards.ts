// What a member card shows: how it stands, how many of its seats are taken, its one line. No React
// and no words here.
import type {
  ClaudeEngine,
  CrewCondition,
  CrewGoal,
  CrewMember,
  CrewProblem,
  CrewTask,
  CrewWorker,
  PluginActor,
} from '@/ipc/types';
import type { ShownWorker, SignInTrouble } from '../../model/signIns';
import { stillAhead } from '../../model/words';
import { isAccount, providerOfWorker, workerKey } from '../../model/workers';

export type CardState = 'ready' | 'working' | 'resting' | 'unavailable' | 'held' | 'unknown';

/** Its one line, as data. */
export type CardLine =
  | { kind: 'ready' | 'unknown' }
  /** What it does now: the first title, how many more, and the first's place in the build queue. */
  | { kind: 'doing'; title: string; more: number; buildQueue?: number }
  /** A task of it waits for the person's answer. */
  | { kind: 'asking' }
  /** Nothing at work, and a task of it waits for the lead to decide on a command. */
  | { kind: 'approval' }
  /** Nothing at work, and tasks of it wait for conditions: the longest waiting's, how many more. */
  | { kind: 'condition'; condition?: CrewCondition; more: number }
  /**
   * At a usage limit: its worker's, or with `family` only that model family's (Antigravity's
   * Claude/GPT), which its new tasks run in while the worker's `others` go on.
   */
  | { kind: 'resting'; until?: string; family?: { name: string; others: string[] } }
  /** Held by the person, or by the plugin `by` names. */
  | { kind: 'held'; running: number; by?: PluginActor }
  /** `trouble`: what a `signed_out` comes to where no account has to sign in again. */
  | { kind: 'problem'; problem: CrewProblem | 'gone'; trouble?: SignInTrouble };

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
): { id: string; title: string; buildQueue?: number }[] {
  const working = tasks
    .filter((task) => task.member === member.id && task.state === 'working')
    .toSorted((a, b) => (a.startedAt ?? a.createdAt).localeCompare(b.startedAt ?? b.createdAt));
  return member.isLead ? [...ledBy(member, goals), ...working] : working;
}

/** A task of it asks to run a command, and the lead decides. */
const asksLeadToRun = (task: CrewTask) =>
  task.state === 'asking' && task.next === 'lead' && task.question?.command !== undefined;

/** With nothing at work: what holds its tasks up, else that it is free. */
function stuckOn(mine: readonly CrewTask[]): CardLine {
  if (mine.some(asksLeadToRun)) return { kind: 'approval' };
  const waits = mine
    .filter((task) => task.state === 'waiting' && task.wait?.reason === 'condition')
    .toSorted((a, b) => a.since.localeCompare(b.since));
  const [first] = waits;
  if (!first) return { kind: 'ready' };
  const condition = first.wait?.condition;
  return { kind: 'condition', ...(condition ? { condition } : {}), more: waits.length - 1 };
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
  worker: ShownWorker | null | undefined;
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
    const by = member.heldBy ? { by: member.heldBy } : {};
    return { ...base, state: 'held', line: { kind: 'held', running: doing.length, ...by } };
  }
  if (worker === undefined) return { ...base, state: 'unknown', line: { kind: 'unknown' } };
  if (worker === null) {
    return { ...base, state: 'unavailable', line: { kind: 'problem', problem: 'gone' } };
  }
  if (worker.state === 'unavailable') {
    const problem = worker.problem ?? 'cannot_start';
    const trouble = worker.trouble ? { trouble: worker.trouble } : {};
    return { ...base, state: 'unavailable', line: { kind: 'problem', problem, ...trouble } };
  }
  if (worker.state === 'resting') {
    const until = stillAhead(worker.until, now);
    return { ...base, state: 'resting', line: { kind: 'resting', ...(until ? { until } : {}) } };
  }
  // The worker works, but not in the model family this card's new tasks run in.
  const familyRest = worker.familyRests?.find((rest) => rest.cards.includes(member.id));
  if (familyRest) {
    const until = stillAhead(familyRest.until, now);
    return {
      ...base,
      state: 'resting',
      line: {
        kind: 'resting',
        ...(until ? { until } : {}),
        family: { name: familyRest.family, others: familyRest.others ?? [] },
      },
    };
  }
  const state: CardState = doing.length > 0 ? 'working' : 'ready';
  if (mine.some((task) => task.state === 'asking' && task.next === 'you')) {
    return { ...base, state, line: { kind: 'asking' } };
  }
  const [first] = doing;
  if (first) {
    const queue = first.buildQueue;
    return {
      ...base,
      state,
      line: {
        kind: 'doing',
        title: first.title,
        more: doing.length - 1,
        ...(queue !== undefined && queue > 0 ? { buildQueue: queue } : {}),
      },
    };
  }
  return { ...base, state, line: stuckOn(mine) };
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

const isFree = (worker: CrewWorker) => worker.state === 'ready' || worker.state === 'working';

/**
 * Who a new card starts with: someone free who has no card here yet, else the first lead. An
 * account's Antigravity, which the person is told something of before, only where nobody else is
 * free.
 */
export function firstWorker(
  workers: readonly CrewWorker[],
  members: readonly CrewMember[],
): CrewWorker | undefined {
  const isOther = ({ worker }: CrewWorker) => providerOfWorker(worker) !== 'antigravity';
  const other = firstOf(workers.filter(isOther), members);
  return other && isFree(other) ? other : firstOf(workers, members);
}

function firstOf(
  workers: readonly CrewWorker[],
  members: readonly CrewMember[],
): CrewWorker | undefined {
  const used = new Set(members.map((member) => workerKey(member.worker)));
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
