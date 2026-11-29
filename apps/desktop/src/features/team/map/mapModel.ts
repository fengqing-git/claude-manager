import type { InstanceId, TeamJob } from '@/ipc/types';
import { type BoardContext, NO_CONTEXT, needsYou, stageOf } from '../boardModel';
import { isWorking } from '../jobState';

/** What a task's mark says at a glance; each family has its own tone. */
export type MapFamily =
  | 'running'
  | 'needsYou'
  | 'review'
  | 'changes'
  | 'failed'
  | 'paused'
  | 'queued'
  | 'done'
  | 'cancelled';

export const FAMILIES: readonly MapFamily[] = [
  'running',
  'needsYou',
  'failed',
  'review',
  'changes',
  'paused',
  'queued',
  'done',
  'cancelled',
];

/** The goal of the tasks no known conversation handed out; conversation ids are UUIDs. */
export const OTHER_GOAL = 'other';
/** The one node the finished goals fold into on a busy map. */
export const FINISHED_GROUP = 'finished';

export interface MapTask {
  id: string;
  job: TeamJob;
  family: MapFamily;
  /** Its worker is busy on it this moment: the branch into it flows. */
  isActive: boolean;
  /** Over: drawn small and muted on the outer side. */
  isEnded: boolean;
}

export interface MapGoal {
  /** The conversation's id, or `OTHER_GOAL`. */
  key: string;
  conversation: string | null;
  /** Oldest first, a stable order. */
  tasks: MapTask[];
  /** The order its pills take once it opens: what moves first, the ended last. */
  pillOrder: MapTask[];
  counts: Record<MapFamily, number>;
  /** Tasks waiting on the person, as the board's 需要你處理 counts them. */
  needsYou: number;
  done: number;
  /** Every task but the cancelled ones: what progress is measured against. */
  total: number;
  /** Nothing is running and all of it is done. */
  isFinished: boolean;
  /** When this page first saw the goal: orders goals so that none trades places. */
  firstSeen: number;
  /** For the group of finished goals (`FINISHED_GROUP`): how many it holds. */
  folded?: number;
}

export interface LeaderMap {
  leader: InstanceId;
  goals: MapGoal[];
  running: number;
  needsYou: number;
  done: number;
  total: number;
}

export interface LeaderSummary {
  leader: InstanceId;
  running: number;
  needsYou: number;
  tasks: number;
}

/** First-seen times by goal key, kept by the page across updates. */
export type GoalMemory = Map<string, number>;

export function familyOf(job: TeamJob, context: BoardContext = NO_CONTEXT): MapFamily {
  if (job.state === 'failed') return 'failed';
  if (needsYou(job, context)) return 'needsYou';
  // A question for the main account is part of the work under way, as on the board.
  return stageOf(job);
}

export const progressOf = (goal: Pick<MapGoal, 'done' | 'total'>): number =>
  goal.total === 0 ? 0 : goal.done / goal.total;

const created = (job: TeamJob) => Date.parse(job.createdAt) || 0;

const byAge = (a: TeamJob, b: TeamJob) =>
  created(a) - created(b) || (a.id < b.id ? -1 : a.id > b.id ? 1 : 0);

function emptyCounts(): Record<MapFamily, number> {
  return Object.fromEntries(FAMILIES.map((family) => [family, 0])) as Record<MapFamily, number>;
}

function goalOf(
  key: string,
  jobs: TeamJob[],
  context: BoardContext,
  memory: GoalMemory | undefined,
): MapGoal {
  const sorted = [...jobs].sort(byAge);
  const counts = emptyCounts();
  let waiting = 0;
  const tasks = sorted.map((job): MapTask => {
    const family = familyOf(job, context);
    counts[family] += 1;
    if (needsYou(job, context)) waiting += 1;
    return {
      id: job.id,
      job,
      family,
      isActive: isWorking(job.state),
      isEnded: family === 'done' || family === 'cancelled',
    };
  });
  const oldest = sorted[0] ? created(sorted[0]) : 0;
  const known = memory?.get(key);
  const firstSeen = known === undefined ? oldest : Math.min(known, oldest);
  memory?.set(key, firstSeen);
  const total = tasks.length - counts.cancelled;
  return {
    key,
    conversation: key === OTHER_GOAL ? null : key,
    tasks,
    pillOrder: inPillOrder(tasks),
    counts,
    needsYou: waiting,
    done: counts.done,
    total,
    isFinished: counts.running === 0 && counts.done === total,
    firstSeen,
  };
}

/** Goals in the order they first appeared; the tasks of no known conversation come last. */
export function compareGoals(a: MapGoal, b: MapGoal): number {
  const last = (goal: MapGoal) =>
    goal.key === FINISHED_GROUP ? 2 : goal.key === OTHER_GOAL ? 1 : 0;
  return (
    last(a) - last(b) || a.firstSeen - b.firstSeen || (a.key < b.key ? -1 : a.key > b.key ? 1 : 0)
  );
}

/** Fewer finished goals than this stay on the map one by one. */
const FOLD_FROM = 2;

/**
 * The goals a busy map shows: the finished ones fold into one group (`FINISHED_GROUP`), which
 * opens to show them again. A goal comes out of the group as soon as anything in it moves, and
 * the goal open as a mind map (`keep`) never folds under the person's eyes.
 */
export function foldFinished(
  goals: readonly MapGoal[],
  showFinished: boolean,
  keep: string | null = null,
): MapGoal[] {
  const finished = goals.filter((goal) => goal.isFinished && goal.key !== keep);
  if (finished.length < FOLD_FROM) return [...goals];
  const group: MapGoal = {
    key: FINISHED_GROUP,
    conversation: null,
    tasks: [],
    pillOrder: [],
    counts: emptyCounts(),
    needsYou: 0,
    done: finished.reduce((sum, goal) => sum + goal.done, 0),
    total: finished.reduce((sum, goal) => sum + goal.total, 0),
    isFinished: true,
    firstSeen: Number.POSITIVE_INFINITY,
    folded: finished.length,
  };
  const folded = new Set(finished.map((goal) => goal.key));
  return [...(showFinished ? goals : goals.filter((goal) => !folded.has(goal.key))), group];
}

/**
 * What the layout and the lines depend on: which tasks are in which goal, in which family, and
 * whether their worker is busy. A new step changes none of it, so it redraws only its words.
 */
export function layoutKeyOf(goals: readonly MapGoal[]): string {
  return goals
    .map(
      (goal) =>
        `${goal.key}:${goal.tasks.map((task) => `${task.id}.${task.family}.${task.isActive ? 1 : 0}`).join(',')}`,
    )
    .join('|');
}

/** One main account's tasks as goals: each conversation that handed some out is one. */
export function leaderMap(
  leader: InstanceId,
  jobs: readonly TeamJob[],
  context: BoardContext = NO_CONTEXT,
  memory?: GoalMemory,
): LeaderMap {
  const byGoal = new Map<string, TeamJob[]>();
  for (const job of jobs) {
    if (job.leader !== leader) continue;
    const key = job.conversation || OTHER_GOAL;
    const list = byGoal.get(key);
    if (list) list.push(job);
    else byGoal.set(key, [job]);
  }
  const goals = [...byGoal].map(([key, list]) => goalOf(key, list, context, memory));
  goals.sort(compareGoals);
  const sum = (pick: (goal: MapGoal) => number) =>
    goals.reduce((total, goal) => total + pick(goal), 0);
  return {
    leader,
    goals,
    running: sum((goal) => goal.counts.running),
    needsYou: sum((goal) => goal.needsYou),
    done: sum((goal) => goal.done),
    total: sum((goal) => goal.total),
  };
}

/** Every main account with tasks, in the order the accounts list gives. */
export function leaderSummaries(
  jobs: readonly TeamJob[],
  order: readonly InstanceId[],
  context: BoardContext = NO_CONTEXT,
): LeaderSummary[] {
  const byLeader = new Map<InstanceId, LeaderSummary>();
  for (const job of jobs) {
    const summary = byLeader.get(job.leader) ?? {
      leader: job.leader,
      running: 0,
      needsYou: 0,
      tasks: 0,
    };
    summary.tasks += 1;
    const family = familyOf(job, context);
    if (family === 'running') summary.running += 1;
    if (needsYou(job, context)) summary.needsYou += 1;
    byLeader.set(job.leader, summary);
  }
  const rank = (leader: InstanceId) => {
    const at = order.indexOf(leader);
    return at === -1 ? order.length : at;
  };
  return [...byLeader.values()].sort(
    (a, b) => rank(a.leader) - rank(b.leader) || (a.leader < b.leader ? -1 : 1),
  );
}

/** The account the map opens on: the one remembered if it still has tasks, else the busiest. */
export function pickLeader(
  summaries: readonly LeaderSummary[],
  remembered: InstanceId | null,
): InstanceId | null {
  if (remembered && summaries.some((summary) => summary.leader === remembered)) return remembered;
  let best: LeaderSummary | null = null;
  for (const summary of summaries) {
    if (!best || summary.running > best.running) best = summary;
  }
  return best?.leader ?? null;
}

/** The order a goal's tasks take as pills: what moves first, what ended last. */
const PILL_ORDER: Record<MapFamily, number> = {
  running: 0,
  needsYou: 1,
  failed: 2,
  review: 3,
  changes: 4,
  paused: 5,
  queued: 6,
  done: 7,
  cancelled: 8,
};

const ended = (job: TeamJob) => Date.parse(job.runEndedAt ?? job.updatedAt) || 0;
const started = (job: TeamJob) => Date.parse(job.runStartedAt ?? job.createdAt) || 0;

export function comparePills(a: MapTask, b: MapTask): number {
  const family = PILL_ORDER[a.family] - PILL_ORDER[b.family];
  if (family !== 0) return family;
  if (a.isEnded) return ended(b.job) - ended(a.job) || byAge(a.job, b.job);
  if (a.family === 'running') return started(a.job) - started(b.job) || byAge(a.job, b.job);
  return byAge(a.job, b.job);
}

/** `comparePills`, with every time read once rather than at each comparison. */
function inPillOrder(tasks: readonly MapTask[]): MapTask[] {
  const keyed = tasks.map((task, age) => {
    const time = task.isEnded
      ? -ended(task.job)
      : task.family === 'running'
        ? started(task.job)
        : 0;
    return { task, family: PILL_ORDER[task.family], time, age };
  });
  keyed.sort((a, b) => a.family - b.family || a.time - b.time || a.age - b.age);
  return keyed.map((entry) => entry.task);
}

/** A dependency drawn between two tasks of the same map: `from` must be accepted first. */
export interface MapDependency {
  key: string;
  from: string;
  to: string;
}

export function dependenciesIn(map: LeaderMap): MapDependency[] {
  const present = new Set(map.goals.flatMap((goal) => goal.tasks.map((task) => task.id)));
  const edges: MapDependency[] = [];
  for (const goal of map.goals) {
    for (const task of goal.tasks) {
      for (const from of task.job.dependsOn ?? []) {
        if (present.has(from) && from !== task.id) {
          edges.push({ key: `${from}>${task.id}`, from, to: task.id });
        }
      }
    }
  }
  return edges;
}
