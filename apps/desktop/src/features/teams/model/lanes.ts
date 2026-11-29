// The 看板: one lane per role, its members' places and its tasks, what needs a look first.
import { isQuotaWait } from '@/features/team/quotaModel';
import type { Team, TeamJob, TeamJobState, TeamRole } from '@/ipc/types';
import { LEAD_ROLE } from '../roles/roleName';
import { isEnded, isLegacy, isRunning, jobsOfTeam } from './teamJobs';

export interface BoardOptions {
  /** Only the tasks of this goal. */
  goal: string | null;
  /** Leave out the tasks that ended. */
  onlyOpen: boolean;
  /** Show the lanes of roles with members but no tasks. */
  showQuiet: boolean;
  now: number;
}

export interface Lane {
  role: TeamRole;
  jobs: TeamJob[];
  running: number;
  capacity: number;
  /** Something of it runs now: the lane is marked. */
  isBusy: boolean;
}

export interface Board {
  lanes: Lane[];
  /** Roles with members and no tasks, while their lanes are hidden. */
  quiet: TeamRole[];
  /**
   * 待安排: tasks waiting on a role the team does not have yet (a suggestion card would add
   * it back), shown before the lanes.
   */
  parked: TeamJob[];
}

/** Ended tasks stay on the board this long. */
const ENDED_SHOWN_MS = 12 * 60 * 60_000;

const RANK: Readonly<Record<TeamJobState, number>> = {
  waiting_answer: 0,
  starting: 1,
  working: 1,
  pausing: 1,
  changes_requested: 2,
  paused: 3,
  review: 4,
  queued: 5,
  failed: 6,
  done: 7,
  cancelled: 8,
};

function rankOf(job: TeamJob): number {
  if (job.state === 'waiting_answer' && job.question?.to !== 'owner') return 1;
  // Waiting on the person's suggestion card: theirs to act on, as a question is.
  if (job.state === 'queued' && job.waiting?.reason === 'needs_owner') return 0;
  if (job.state === 'queued' && isQuotaWait(job)) return 3;
  return RANK[job.state];
}

export function compareCards(first: TeamJob, second: TeamJob): number {
  const byRank = rankOf(first) - rankOf(second);
  if (byRank !== 0) return byRank;
  // Ended ones newest first; the others in the order they were handed out.
  if (isEnded(first.state)) return second.updatedAt.localeCompare(first.updatedAt);
  return first.rank - second.rank;
}

function isShown(job: TeamJob, options: BoardOptions): boolean {
  if (job.state === 'cancelled') return false;
  if (options.goal !== null && job.place?.goal !== options.goal) return false;
  if (!isEnded(job.state)) return true;
  if (options.onlyOpen) return false;
  return options.now - Date.parse(job.updatedAt) < ENDED_SHOWN_MS;
}

export function boardOf(team: Team, jobs: readonly TeamJob[], options: BoardOptions): Board {
  const mine = jobsOfTeam(jobs, team.id).filter((job) => !isLegacy(job));
  const roles = new Set(team.roles.map((role) => role.id));
  const parked = mine
    .filter((job) => job.place?.role !== undefined && !roles.has(job.place.role))
    .filter((job) => isShown(job, options))
    .sort(compareCards);
  const lanes: Lane[] = [];
  const quiet: TeamRole[] = [];
  for (const role of team.roles) {
    if (role.id === LEAD_ROLE) continue;
    const shown = mine.filter((job) => job.place?.role === role.id && isShown(job, options));
    const running = role.members.reduce((sum, member) => sum + member.running, 0);
    const capacity = role.members.reduce((sum, member) => sum + member.concurrency, 0);
    const lane: Lane = {
      role,
      jobs: shown.sort(compareCards),
      running,
      capacity,
      isBusy: shown.some((job) => isRunning(job.state)),
    };
    if (shown.length > 0) lanes.push(lane);
    else if (role.members.length > 0) {
      quiet.push(role);
      if (options.showQuiet) lanes.push(lane);
    }
  }
  return { lanes, quiet, parked };
}
