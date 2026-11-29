// A team's tasks as the 協作 page counts them: the header's summary and the board's numbers.
import { isQuotaWait } from '@/features/team/quotaModel';
import type { Team, TeamGoal, TeamJob, TeamJobState, TeamWorkerView } from '@/ipc/types';
import { jobWorkerKey, type WorkerKey, workerKey } from './workers';

const RUNNING: ReadonlySet<TeamJobState> = new Set(['starting', 'working', 'pausing']);
const ENDED: ReadonlySet<TeamJobState> = new Set(['done', 'failed', 'cancelled']);

export const isRunning = (state: TeamJobState) => RUNNING.has(state);
export const isEnded = (state: TeamJobState) => ENDED.has(state);

export function jobsOfTeam(jobs: readonly TeamJob[] | undefined, team: string): TeamJob[] {
  return (jobs ?? []).filter((job) => job.place?.team === team);
}

/** Old tasks the team took in (舊紀錄): shown apart, read-only once they end. */
export const isLegacy = (job: TeamJob) => job.place?.isLegacy === true;

/** A task stopped on a question only the owner answers. */
export const isAskingYou = (job: TeamJob) =>
  job.state === 'waiting_answer' && job.question?.to === 'owner';

export interface TeamSummary {
  /** Members with a task of this team under way, or leading one of its goals. */
  working: number;
  review: number;
  quotaWait: number;
  /** Ended today, done. */
  doneToday: number;
  /** Tasks of the team that changed hands today. */
  handedOverToday: number;
  running: number;
  /** Old tasks (舊紀錄) stopped on a question for the owner. */
  legacyAsks: number;
}

function isToday(at: string, now: number): boolean {
  return new Date(at).toDateString() === new Date(now).toDateString();
}

export function teamSummary(
  team: Team,
  jobs: readonly TeamJob[],
  goals: readonly TeamGoal[] | undefined,
  workers: readonly TeamWorkerView[] | undefined,
  now: number,
): TeamSummary {
  const all = jobsOfTeam(jobs, team.id);
  const mine = all.filter((job) => !isLegacy(job));
  const busy = new Set<WorkerKey>();
  for (const job of mine) {
    const key = jobWorkerKey(job);
    if (key && isRunning(job.state)) busy.add(key);
  }
  for (const goal of goals ?? []) {
    if (goal.lead && (goal.state === 'running' || goal.state === 'starting')) {
      busy.add(workerKey(goal.lead.worker));
    }
  }
  // A member the scheduler says works for this team counts, though its task was not read yet.
  for (const view of workers ?? []) {
    const isHere = view.assignments.some((one) => one.team === team.id && one.running > 0);
    if (isHere && view.state === 'working') busy.add(workerKey(view.worker));
  }
  return {
    working: busy.size,
    review: mine.filter((job) => job.state === 'review').length,
    quotaWait: mine.filter(isQuotaWait).length,
    doneToday: mine.filter((job) => job.state === 'done' && isToday(job.updatedAt, now)).length,
    handedOverToday: mine.filter(
      (job) => (job.place?.handovers ?? 0) > 0 && isToday(job.updatedAt, now),
    ).length,
    running: mine.filter((job) => isRunning(job.state)).length,
    legacyAsks: all.filter((job) => isLegacy(job) && isAskingYou(job)).length,
  };
}
