// The part of the daemon's scheduler for the tasks of a team's roles that the mock plays
// (`team/scheduler/roles.rs`, `team/roles/switch.rs`): a member paused or signed out leaves its
// tasks to the next member of their roles, or they wait for it; a team whose factory is off holds
// its queue; and `team.reassign {to}` names a member only while that one can take the task.
import type {
  Team,
  TeamActivity,
  TeamHandoverCause,
  TeamJob,
  TeamJobState,
  TeamMemberName,
  TeamMemberRef,
  TeamRole,
  TeamWaiting,
  TeamWorkerState,
  TeamWorkerView,
} from '../../types';
import type { MockRuntime } from '../runtime';
import { teamOf } from '../team';

/** Why a member may not take a task now, in the daemon's words and its `reason`. */
export type MemberRefusal = { reason: string; message: string };

/** What the role tasks' scheduling needs of the teams' mock. */
export interface RoleWorkHost {
  runtime: MockRuntime;
  teams(): readonly Team[];
  workers(): TeamWorkerView[];
  addActivity(team: string, entry: Omit<TeamActivity, 'seq'>): void;
  /** `budget_reached` while the team has used its hours for the day. */
  budgetWait(team: Team): TeamWaiting | null;
}

/** A run its member leaves goes on with the next one as its step ends (`hand_over_running`). */
const RUNNING: ReadonlySet<TeamJobState> = new Set(['starting', 'working']);
const WAITING: ReadonlySet<TeamJobState> = new Set(['queued', 'changes_requested']);
/** Members that take no task now. */
const OUT: ReadonlySet<TeamWorkerState> = new Set([
  'held',
  'signed_out',
  'five_hour_limit',
  'weekly_limit',
  'unavailable',
]);

function keyOf(worker: TeamMemberRef): string {
  return 'account' in worker ? `account:${worker.account}` : `agent:${worker.agent}`;
}

function workerOf(job: TeamJob): TeamMemberRef | null {
  return job.helper ? { account: job.helper } : job.agent ? { agent: job.agent } : null;
}

function isSame(worker: TeamMemberRef | null, other: TeamMemberRef): boolean {
  return worker !== null && keyOf(worker) === keyOf(other);
}

function leavingCause(view: TeamWorkerView | undefined): TeamHandoverCause | null {
  return view?.state === 'held'
    ? 'member_held'
    : view?.state === 'signed_out'
      ? 'sign_in_ended'
      : null;
}

export class MockRoleWork {
  /** Role tasks the mock made wait: how they were before, and the wait it gave them. */
  private readonly kept = new Map<
    string,
    { state: TeamJobState; waiting?: TeamWaiting; set: TeamWaiting }
  >();

  constructor(private readonly host: RoleWorkHost) {}

  /**
   * Looks at every task of a role again, as the scheduler does after members or a factory
   * changed: one whose member may not work goes to the next member, or waits for one.
   */
  replan(): void {
    const views = new Map(this.host.workers().map((view) => [keyOf(view.worker), view]));
    const jobs = teamOf(this.host.runtime).allJobs();
    for (const team of this.host.teams()) {
      for (const job of jobs) {
        const place = job.place;
        if (place?.team !== team.id || !place.role || place.isLegacy) continue;
        const role = team.roles.find((one) => one.id === place.role);
        if (role) this.consider(team, role, job, views);
      }
    }
  }

  /**
   * Why `to` may not take `job` of its role now, as `may_take_now` says it; null when it may:
   * it must be in the role, not paused, signed in, past no usage limit, with a free place.
   * `reason` is the daemon's word for it (`params.reason`).
   */
  refusal(job: TeamJob, to: TeamMemberRef): MemberRefusal | null {
    const role = this.host
      .teams()
      .find((team) => team.id === job.place?.team)
      ?.roles.find((one) => one.id === job.place?.role);
    const member = role?.members.find((one) => keyOf(one.worker) === keyOf(to));
    if (!role || !member) {
      return { reason: 'not_in_role', message: "that worker is not a member of the task's role" };
    }
    const name = member.name;
    const view = this.host.workers().find((one) => keyOf(one.worker) === keyOf(to));
    if (view?.state === 'held') {
      return { reason: 'member_held', message: `${name} is paused; let it work again first` };
    }
    if (view?.state === 'signed_out') {
      return {
        reason: 'member_signed_out',
        message: `${name}'s Claude Code sign-in ended; sign in again in its terminal first`,
      };
    }
    if (view?.state === 'five_hour_limit' || view?.state === 'weekly_limit') {
      return {
        reason: 'member_limited',
        message: `${name} reached a usage limit until ${view.until ?? 'it resets'}; pick another member`,
      };
    }
    const running = teamOf(this.host.runtime)
      .allJobs()
      .filter(
        (other) =>
          other.place?.team === job.place?.team &&
          other.place?.role === role.id &&
          ['starting', 'working', 'pausing'].includes(other.state) &&
          isSame(workerOf(other), to),
      ).length;
    if (running >= member.concurrency) {
      return {
        reason: 'assignment_full',
        message: `${name} already runs ${running} of this role's tasks, as many as it takes at once`,
      };
    }
    if ('agent' in to && view?.limit !== undefined && view.running.length >= view.limit) {
      return {
        reason: 'member_full',
        message: `${name} already works on ${view.running.length} tasks, as many as it takes at once`,
      };
    }
    return null;
  }

  private consider(
    team: Team,
    role: TeamRole,
    job: TeamJob,
    views: ReadonlyMap<string, TeamWorkerView>,
  ): void {
    const isRunning = RUNNING.has(job.state);
    if (!isRunning && !WAITING.has(job.state)) return;
    const worker = workerOf(job);
    const cause = worker ? leavingCause(views.get(keyOf(worker))) : null;
    // Prerequisites first, then the team's factory, then the role's members (`consider`).
    const isUnmet = !isRunning && this.isUnmet(job);
    const isHeldBack = !isRunning && (isUnmet || !team.factoryRunning);
    if (worker && cause && !isHeldBack) {
      const next = this.nextMember(role, worker, views);
      if (next) {
        this.handOver(team, job, worker, next, cause);
        return;
      }
      if (isRunning) {
        this.wait(job, this.nobody(role, views));
        return;
      }
    }
    if (isRunning) return;
    // After the factory, before picking a member: no run starts once the day's hours are used.
    const budget = isUnmet || !team.factoryRunning ? null : this.host.budgetWait(team);
    const waiting: TeamWaiting | null = isUnmet
      ? null
      : !team.factoryRunning
        ? { reason: 'factory_paused' }
        : budget
          ? budget
          : (!worker || cause) && !this.hasAble(role, worker, views)
            ? this.nobody(role, views)
            : null;
    // A wait at a limit is the role samples' own; only what the person can end is set here.
    const isOurs =
      waiting?.reason === 'factory_paused' ||
      waiting?.reason === 'budget_reached' ||
      waiting?.rest === 'held' ||
      waiting?.rest === 'sign_in_ended';
    if (waiting && isOurs) this.wait(job, waiting);
    else if (job.waiting?.reason === 'budget_reached' && !this.kept.has(job.id)) {
      // Held by a budget the mock did not set (a sample): it waits its turn now.
      teamOf(this.host.runtime).changeJob(job.id, { waiting: { reason: 'workers_busy' } });
    } else this.restore(job);
  }

  private isUnmet(job: TeamJob): boolean {
    const jobs = teamOf(this.host.runtime).allJobs();
    return (job.dependsOn ?? []).some(
      (id) => jobs.find((other) => other.id === id)?.state !== 'done',
    );
  }

  private canTake(view: TeamWorkerView | undefined): boolean {
    return view !== undefined && !OUT.has(view.state);
  }

  private hasAble(
    role: TeamRole,
    left: TeamMemberRef | null,
    views: ReadonlyMap<string, TeamWorkerView>,
  ): boolean {
    return role.members.some(
      (member) =>
        (!left || keyOf(member.worker) !== keyOf(left)) &&
        this.canTake(views.get(keyOf(member.worker))),
    );
  }

  /** The member after `left` in the role's order, going round, that can take the task. */
  private nextMember(
    role: TeamRole,
    left: TeamMemberRef,
    views: ReadonlyMap<string, TeamWorkerView>,
  ): TeamMemberName | null {
    const at = role.members.findIndex((member) => keyOf(member.worker) === keyOf(left));
    const ordered = [...role.members.slice(at + 1), ...role.members.slice(0, Math.max(at, 0))];
    const next = ordered.find(
      (member) =>
        keyOf(member.worker) !== keyOf(left) && this.canTake(views.get(keyOf(member.worker))),
    );
    return next ? { worker: next.worker, name: next.name } : null;
  }

  /**
   * Why nobody in the role takes it (`nobody`): the member back first at a limit, then one
   * paused or signed out, which the person can let go on.
   */
  private nobody(role: TeamRole, views: ReadonlyMap<string, TeamWorkerView>): TeamWaiting {
    const members = role.members.map((member) => ({
      who: { worker: member.worker, name: member.name },
      view: views.get(keyOf(member.worker)),
    }));
    const back = members
      .filter(({ view }) => view?.until && ['five_hour_limit', 'weekly_limit'].includes(view.state))
      .sort((first, second) =>
        (first.view?.until ?? '').localeCompare(second.view?.until ?? ''),
      )[0];
    if (back?.view?.until) {
      return {
        reason: 'worker_resting',
        rest: 'quota',
        until: back.view.until,
        window: back.view.state === 'weekly_limit' ? 'weekly' : 'five_hour',
        worker: back.who,
      };
    }
    const resting = members.find(
      ({ view }) => view?.state === 'held' || view?.state === 'signed_out',
    );
    if (resting?.view) {
      return {
        reason: 'worker_resting',
        rest: resting.view.state === 'held' ? 'held' : 'sign_in_ended',
        worker: resting.who,
      };
    }
    return { reason: 'no_eligible_worker' };
  }

  /** The next member goes on with the task in its worktree and branch, at once. */
  private handOver(
    team: Team,
    job: TeamJob,
    left: TeamMemberRef,
    next: TeamMemberName,
    cause: TeamHandoverCause,
  ): void {
    const runtime = this.host.runtime;
    const from: TeamMemberName = { worker: left, name: job.helperName };
    this.kept.delete(job.id);
    teamOf(runtime).changeJob(job.id, {
      ...('account' in next.worker
        ? { helper: next.worker.account, agent: undefined }
        : { agent: next.worker.agent, helper: undefined }),
      helperName: next.name,
      ...(WAITING.has(job.state) ? { state: 'working' as const, waiting: undefined } : {}),
      place: { team: team.id, ...job.place, handovers: (job.place?.handovers ?? 0) + 1 },
    });
    this.host.addActivity(team.id, {
      at: runtime.timestamp(),
      role: job.place?.role,
      job: job.id,
      worker: next,
      what: {
        kind: 'handedOver',
        from,
        cause,
        contextKept: 'account' in left && 'account' in next.worker && job.session !== undefined,
      },
    });
  }

  private wait(job: TeamJob, waiting: TeamWaiting): void {
    const kept = this.kept.get(job.id);
    this.kept.set(job.id, {
      state: kept?.state ?? job.state,
      waiting: kept ? kept.waiting : job.waiting,
      set: waiting,
    });
    if (WAITING.has(job.state) && JSON.stringify(job.waiting) === JSON.stringify(waiting)) return;
    teamOf(this.host.runtime).changeJob(job.id, {
      state: WAITING.has(job.state) ? job.state : 'queued',
      waiting,
    });
  }

  /** What made it wait is over: it is as it was before, if nothing else changed it since. */
  private restore(job: TeamJob): void {
    const kept = this.kept.get(job.id);
    if (!kept) return;
    this.kept.delete(job.id);
    if (!WAITING.has(job.state) || JSON.stringify(job.waiting) !== JSON.stringify(kept.set)) return;
    teamOf(this.host.runtime).changeJob(job.id, { state: kept.state, waiting: kept.waiting });
  }
}
