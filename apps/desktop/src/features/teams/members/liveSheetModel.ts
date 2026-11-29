// What a member's live view says of it (v3「泳道」): how it stands now, the task it works on, the
// model it runs on there, and the times work changed hands to or from it.
import type {
  Team,
  TeamActivity,
  TeamGoal,
  TeamJob,
  TeamMember,
  TeamRole,
  TeamWorkerView,
} from '@/ipc/types';
import { isRunning } from '../model/teamJobs';
import { workerKey } from '../model/workers';
import { endedJobs, goalsLedBy, memberJobs } from './memberLines';

export type LiveStanding =
  | { kind: 'working'; since: string | null }
  | { kind: 'leading'; goals: number }
  | { kind: 'resting'; until: string | null }
  | { kind: 'held' }
  | { kind: 'problem' }
  | { kind: 'idle' };

/** How the member stands, its own state first: paused or resting outranks the work it holds. */
export function liveStanding(
  view: TeamWorkerView,
  current: TeamJob | undefined,
  led: readonly TeamGoal[],
): LiveStanding {
  switch (view.state) {
    case 'held':
      return { kind: 'held' };
    case 'five_hour_limit':
    case 'weekly_limit':
    case 'resting':
      return { kind: 'resting', until: view.until ?? null };
    case 'signed_out':
    case 'unavailable':
      return { kind: 'problem' };
    default:
      break;
  }
  if (current && isRunning(current.state)) {
    return { kind: 'working', since: current.runStartedAt ?? current.updatedAt };
  }
  if (led.length > 0) return { kind: 'leading', goals: led.length };
  return { kind: 'idle' };
}

/** The member's tasks in this team, under way and waiting first, then the latest it ended. */
export function liveTasks(view: TeamWorkerView, team: Team, jobs: readonly TeamJob[]): TeamJob[] {
  return [...memberJobs(view, team, jobs), ...endedJobs(view, team, jobs).slice(0, 10)];
}

/** The task the view follows: the one asked for while it is the member's, else the running one. */
export function currentTask(
  tasks: readonly TeamJob[],
  wanted: string | undefined,
): TeamJob | undefined {
  return tasks.find((job) => job.id === wanted) ?? tasks.find((job) => isRunning(job.state));
}

export function ledGoals(view: TeamWorkerView, goals: readonly TeamGoal[]): TeamGoal[] {
  return goalsLedBy(view, goals);
}

/** The member's place in `role`, for its own model, effort and how many it runs at once. */
export function seatOf(view: TeamWorkerView, role: TeamRole | undefined): TeamMember | undefined {
  const key = workerKey(view.worker);
  return role?.members.find((member) => workerKey(member.worker) === key);
}

/** What the member runs on in `role`: its own choice, else the role's. */
export function choiceOf(
  view: TeamWorkerView,
  role: TeamRole | undefined,
): { model?: string; effort?: string } {
  const seat = seatOf(view, role);
  const model = seat?.model ?? role?.model;
  const effort = seat?.effort ?? role?.effort;
  return { ...(model ? { model } : {}), ...(effort ? { effort } : {}) };
}

/** How many of the five effort bars light: low one, max (and anything above) all five. */
export function effortLevel(effort: string | undefined): number {
  switch (effort) {
    case 'minimal':
    case 'low':
      return 1;
    case 'medium':
      return 2;
    case 'high':
      return 3;
    case 'xhigh':
      return 4;
    case 'max':
    case 'ultra':
      return 5;
    default:
      return 0;
  }
}

/** `id` is the feed entry's: two hand-overs in the same moment stay two lines. */
export type HandoverLine = { id: string } & (
  | { kind: 'took'; at: string; job?: string; from: string; contextKept: boolean; cause?: string }
  | { kind: 'left'; at: string; job?: string; to: string; cause?: string }
  | { kind: 'ledGoal'; at: string; goal?: string; from: string | null; cause?: string }
  | { kind: 'leftGoal'; at: string; goal?: string; to: string; cause?: string }
);

/** The times work changed hands to or from the member, newest first, from the team's feed. */
export function handoverLines(
  view: TeamWorkerView,
  activity: readonly TeamActivity[] | undefined,
): HandoverLine[] {
  const key = workerKey(view.worker);
  const isMe = (worker: { worker: Parameters<typeof workerKey>[0] } | undefined) =>
    worker !== undefined && workerKey(worker.worker) === key;
  const lines: HandoverLine[] = [];
  for (const entry of activity ?? []) {
    const { what } = entry;
    if (what.kind === 'handedOver') {
      if (isMe(entry.worker)) {
        lines.push({
          id: String(entry.seq),
          kind: 'took',
          at: entry.at,
          ...(entry.job ? { job: entry.job } : {}),
          from: what.from.name,
          contextKept: what.contextKept === true,
          ...(what.cause ? { cause: what.cause } : {}),
        });
      } else if (isMe(what.from) && entry.worker) {
        lines.push({
          id: String(entry.seq),
          kind: 'left',
          at: entry.at,
          ...(entry.job ? { job: entry.job } : {}),
          to: entry.worker.name,
          ...(what.cause ? { cause: what.cause } : {}),
        });
      }
    } else if (what.kind === 'leadChanged') {
      if (isMe(entry.worker)) {
        lines.push({
          id: String(entry.seq),
          kind: 'ledGoal',
          at: entry.at,
          ...(entry.goal ? { goal: entry.goal } : {}),
          from: what.from?.name ?? null,
          ...(what.cause ? { cause: what.cause } : {}),
        });
      } else if (what.from && isMe(what.from) && entry.worker) {
        lines.push({
          id: String(entry.seq),
          kind: 'leftGoal',
          at: entry.at,
          ...(entry.goal ? { goal: entry.goal } : {}),
          to: entry.worker.name,
          ...(what.cause ? { cause: what.cause } : {}),
        });
      }
    }
  }
  return lines.sort((first, second) => Date.parse(second.at) - Date.parse(first.at));
}
