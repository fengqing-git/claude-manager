// 現場: one row for each role of the team, 監工 first, saying what it does now (the goals 監工
// leads, the tasks running and waiting), who its members are and how each stands, the tasks that
// run and the hand-overs under way.
import type {
  Team,
  TeamActivity,
  TeamGoal,
  TeamJob,
  TeamMemberRef,
  TeamRole,
  TeamWorkerState,
  TeamWorkerView,
} from '@/ipc/types';
import { isLegacy, isRunning } from '../model/teamJobs';
import { jobWorkerKey, viewOf, type WorkerKey, workerKey } from '../model/workers';
import { LEAD_ROLE } from '../roles/roleName';

/** How a member chip stands, in this role. */
export type ChipState = 'working' | 'resting' | 'paused' | 'problem' | 'idle';

export interface SceneChip {
  key: WorkerKey;
  worker: TeamMemberRef;
  name: string;
  state: ChipState;
  /** When a resting member comes back, if known. */
  until?: string;
  /** Its state across teams, for the words of a problem. */
  workerState?: TeamWorkerState;
}

export interface SceneTask {
  job: TeamJob;
  /** Who does it now. */
  name: string;
  /** When its latest run started. */
  since: string;
}

export interface SceneHandover {
  from: string;
  to: string;
  /** The member it came from is paused, not resting. */
  isPaused: boolean;
}

export type SceneCount =
  | { kind: 'leading'; goals: number }
  | { kind: 'work'; running: number; queued: number }
  | { kind: 'noMembers' };

export interface SceneRow {
  role: TeamRole;
  isLead: boolean;
  count: SceneCount;
  chips: SceneChip[];
  tasks: SceneTask[];
  handovers: SceneHandover[];
}

const RESTING: ReadonlySet<TeamWorkerState> = new Set([
  'five_hour_limit',
  'weekly_limit',
  'resting',
]);
const PROBLEM: ReadonlySet<TeamWorkerState> = new Set(['signed_out', 'unavailable']);

const isLive = (goal: TeamGoal) =>
  goal.isArchived !== true &&
  goal.lead !== undefined &&
  (goal.state === 'running' || goal.state === 'starting');

/** The goals of the team that run on a lead now: what the daemon lists, and what the goals say. */
function ledGoals(
  team: Team,
  views: readonly TeamWorkerView[] | undefined,
  goals: readonly TeamGoal[] | undefined,
): Map<string, WorkerKey> {
  const led = new Map<string, WorkerKey>();
  for (const view of views ?? []) {
    for (const one of view.leading ?? []) {
      if (one.team === team.id) led.set(one.goal, workerKey(view.worker));
    }
  }
  for (const goal of goals ?? []) {
    if (goal.team === team.id && isLive(goal) && goal.lead) {
      led.set(goal.id, workerKey(goal.lead.worker));
    }
  }
  return led;
}

function chipStateOf(view: TeamWorkerView | undefined, isBusy: boolean): ChipState {
  const state = view?.state;
  if (state === 'held') return 'paused';
  if (state && RESTING.has(state)) return 'resting';
  if (state && PROBLEM.has(state)) return 'problem';
  return isBusy ? 'working' : 'idle';
}

/** The latest hand-over of each task, by task. */
function lastHandovers(activity: readonly TeamActivity[] | undefined): Map<string, TeamActivity> {
  const latest = new Map<string, TeamActivity>();
  for (const entry of activity ?? []) {
    if (entry.what.kind === 'handedOver' && entry.job) latest.set(entry.job, entry);
  }
  return latest;
}

export function sceneRows(
  team: Team,
  views: readonly TeamWorkerView[] | undefined,
  allJobs: readonly TeamJob[],
  goals: readonly TeamGoal[] | undefined,
  activity: readonly TeamActivity[] | undefined,
): SceneRow[] {
  const jobs = allJobs.filter((job) => job.place?.team === team.id && !isLegacy(job));
  const led = ledGoals(team, views, goals);
  const handovers = lastHandovers(activity);
  return team.roles.map((role) => {
    const isLead = role.id === LEAD_ROLE;
    const mine = jobs.filter((job) => job.place?.role === role.id);
    const running = mine.filter((job) => isRunning(job.state));
    const busy = new Set<WorkerKey>();
    if (isLead) for (const key of led.values()) busy.add(key);
    for (const job of running) {
      const key = jobWorkerKey(job);
      if (key) busy.add(key);
    }
    for (const view of views ?? []) {
      const here = view.assignments.find((one) => one.team === team.id && one.role === role.id);
      if (here && here.running > 0) busy.add(workerKey(view.worker));
    }
    const chips = role.members.map((member): SceneChip => {
      const key = workerKey(member.worker);
      const view = viewOf(views, key);
      const state = chipStateOf(view, busy.has(key));
      return {
        key,
        worker: member.worker,
        name: view?.name ?? member.name,
        state,
        ...(state === 'resting' && view?.until ? { until: view.until } : {}),
        ...(view ? { workerState: view.state } : {}),
      };
    });
    // Those at work first; the rest keep the role's order, who takes over next first.
    chips.sort(
      (first, second) => Number(second.state === 'working') - Number(first.state === 'working'),
    );
    const tasks = running.map((job) => ({
      job,
      name: job.helperName || (viewOf(views, jobWorkerKey(job))?.name ?? ''),
      since: job.runStartedAt ?? job.updatedAt,
    }));
    const moves: SceneHandover[] = [];
    for (const job of running) {
      const entry = handovers.get(job.id);
      if (entry?.what.kind !== 'handedOver') continue;
      const from = viewOf(views, workerKey(entry.what.from.worker));
      const isPaused = from?.state === 'held';
      if (!from || !(isPaused || RESTING.has(from.state))) continue;
      const handover = { from: from.name, to: entry.worker?.name ?? job.helperName, isPaused };
      if (!moves.some((one) => one.from === handover.from && one.to === handover.to)) {
        moves.push(handover);
      }
    }
    let count: SceneCount;
    if (isLead) count = { kind: 'leading', goals: led.size };
    else if (role.members.length === 0) count = { kind: 'noMembers' };
    else {
      count = {
        kind: 'work',
        running: running.length,
        queued: mine.filter((job) => job.state === 'queued').length,
      };
    }
    return { role, isLead, count, chips, tasks, handovers: moves };
  });
}

/** Whole minutes since `since`, never below zero. */
export function minutesSince(since: string, now: number): number {
  return Math.max(0, Math.floor((now - Date.parse(since)) / 60_000));
}
