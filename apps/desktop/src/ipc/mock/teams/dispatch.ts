// Automatic dispatch as the daemon plays it (docs/team-dispatch.md), close enough to try the
// interface on: each worker's profile and the person's own settings, a team's policy and its
// roles' kinds, the fallback chain for a new task (named, covering role, related role,
// borrowing, a suggestion card), the cards and what applying one does, and the person moving or
// pinning a task. Scoring stays the daemon's: the mock places tasks, it does not start them.
import {
  CLASS_DEFAULTS,
  classOf,
  DEFAULT_POLICY,
  engineOfAgent,
  kindsOf,
  MAX_LEAD_SELF_MINUTES,
  MAX_TEAM_RUNNING,
  PRESET_KINDS,
  PRESETS,
  policyOf,
  presetKindsOf,
  RELATED_KINDS,
} from '@/features/teams/dispatch/defaults';
import { BUDGET_LIMITS } from '@/features/teams/learning/budget';
import type { Methods } from '../../methods';
import type {
  HostAgent,
  Team,
  TeamActivity,
  TeamJob,
  TeamJobState,
  TeamMemberName,
  TeamMemberRef,
  TeamPlacement,
  TeamProfileCustom,
  TeamQuotaEstimate,
  TeamRole,
  TeamSuggestion,
  TeamSuggestionAction,
  TeamWaiting,
  TeamWork,
  TeamWorkerProfile,
  TeamWorkerView,
  WorkerEngine,
  WorkKind,
} from '../../types';
import type { MockRuntime } from '../runtime';
import { teamOf } from '../team';
import { sampleAgentQuota, sampleProfileCustoms, sampleSuggestions } from './dispatchSamples';
import { presetAvatar } from './samples';

type Handler<M extends keyof Methods> = (
  params: Methods[M]['params'],
) => Methods[M]['result'] | Promise<Methods[M]['result']>;

type DispatchMethod =
  | 'teams.profiles'
  | 'teams.setProfile'
  | 'teams.setDispatchPolicy'
  | 'teams.setRoleKinds'
  | 'teams.suggestions'
  | 'teams.actOnSuggestion'
  | 'teams.placeTask';

/** What dispatch needs of the teams' mock. */
export interface DispatchHost {
  runtime: MockRuntime;
  teams(): readonly Team[];
  /** Changes a team as `teams.*` does: its event goes out and it is answered with. */
  edit(team: string, change: (team: Team) => Team): Team;
  workers(): TeamWorkerView[];
  addActivity(team: string, entry: Omit<TeamActivity, 'seq'>): void;
  /** Why `to` may not take `job` (in the role the job names) now, as the scheduler says it. */
  refusal(job: TeamJob, to: TeamMemberRef): { reason: string; message: string } | null;
}

/** What routing decided for one task. */
export interface Routed {
  role: string;
  placement: TeamPlacement;
  waiting?: TeamWaiting;
}

const LEAD = 'lead';
const MOVABLE: ReadonlySet<TeamJobState> = new Set([
  'queued',
  'changes_requested',
  'paused',
  'failed',
]);
const RUNNING: ReadonlySet<TeamJobState> = new Set(['starting', 'working', 'pausing']);
const ENDED: ReadonlySet<TeamJobState> = new Set(['done', 'failed', 'cancelled']);
const WEEK_MS = 7 * 24 * 60 * 60_000;
const LETTERS = 'abcdefghijklmnopqrstuvwxyz0123456789';

function keyOf(worker: TeamMemberRef): string {
  return 'account' in worker ? `account:${worker.account}` : `agent:${worker.agent}`;
}

function jobWorker(job: TeamJob): string | null {
  return job.helper ? `account:${job.helper}` : job.agent ? `agent:${job.agent}` : null;
}

const sameAction = (first: TeamSuggestionAction, second: TeamSuggestionAction) =>
  JSON.stringify(first) === JSON.stringify(second);

export class MockDispatch {
  private readonly custom: Map<string, TeamProfileCustom>;
  private cards: TeamSuggestion[] = [];

  constructor(private readonly host: DispatchHost) {
    this.custom = sampleProfileCustoms();
  }

  /** The preview's cards, which a quiet mock leaves out unless a test asks for them. */
  seedCards(): void {
    const known = new Set(this.cards.map((card) => card.id));
    for (const card of sampleSuggestions(this.host.runtime.now())) {
      if (!known.has(card.id)) this.cards.push(card);
    }
  }

  handlers() {
    return {
      'teams.profiles': () => structuredClone(this.profiles()),
      'teams.setProfile': ({ worker, strengths, cost }) => {
        const found = this.profiles().find((one) => keyOf(one.worker) === keyOf(worker));
        if (!found) return this.runtime.fail('not_found', 'that worker is not on this computer');
        if (strengths) this.checkKinds('strengths', strengths);
        const key = keyOf(worker);
        if (strengths || cost) {
          this.custom.set(key, { ...(strengths ? { strengths } : {}), ...(cost ? { cost } : {}) });
        } else this.custom.delete(key);
        const profiles = this.profiles();
        this.runtime.emit({ event: 'teams.profiles', data: structuredClone(profiles) });
        for (const team of this.host.teams()) this.reroute(team.id);
        return structuredClone(profiles.find((one) => keyOf(one.worker) === key) ?? found);
      },
      'teams.setDispatchPolicy': ({
        team,
        maxRunning,
        leadMaxMinutes,
        dailyRunHours,
        goalMaxTasks,
        ...rest
      }) => {
        if (leadMaxMinutes !== undefined && !(leadMaxMinutes >= 1 && leadMaxMinutes <= 60)) {
          this.runtime.fail('invalid_request', `leadMaxMinutes is 1 to ${MAX_LEAD_SELF_MINUTES}`, {
            field: 'leadMaxMinutes',
          });
        }
        if (maxRunning !== undefined && !(maxRunning >= 0 && maxRunning <= MAX_TEAM_RUNNING)) {
          this.runtime.fail('invalid_request', `maxRunning is 0 to ${MAX_TEAM_RUNNING}`, {
            field: 'maxRunning',
          });
        }
        // Budgets: 0 removes one, past its limit is refused (`teams::budgets::check`).
        for (const [field, value] of [
          ['dailyRunHours', dailyRunHours],
          ['goalMaxTasks', goalMaxTasks],
        ] as const) {
          const limit = BUDGET_LIMITS[field];
          if (value !== undefined && !(Number.isInteger(value) && value >= 0 && value <= limit)) {
            this.runtime.fail('invalid_request', `${field} is 0 (no limit) to ${limit}`, {
              field,
              reason: 'out_of_range',
              limit: String(limit),
            });
          }
        }
        const changed = this.host.edit(team, (found) => {
          const policy = { ...policyOf(found), ...stripped(rest) };
          if (leadMaxMinutes !== undefined) policy.leadMaxMinutes = leadMaxMinutes;
          if (maxRunning === 0) delete policy.maxRunning;
          else if (maxRunning !== undefined) policy.maxRunning = maxRunning;
          if (dailyRunHours === 0) delete policy.dailyRunHours;
          else if (dailyRunHours !== undefined) policy.dailyRunHours = dailyRunHours;
          if (goalMaxTasks === 0) delete policy.goalMaxTasks;
          else if (goalMaxTasks !== undefined) policy.goalMaxTasks = goalMaxTasks;
          return { ...found, dispatch: policy };
        });
        this.reroute(team);
        return changed;
      },
      'teams.setRoleKinds': ({ team, role, kinds }) => {
        if (role === LEAD) {
          this.runtime.fail('invalid_request', '監工 covers no kind of work', {
            reason: 'lead_role',
          });
        }
        if (kinds) this.checkKinds('kinds', kinds);
        const changed = this.host.edit(team, (found) => {
          const target = found.roles.find((one) => one.id === role);
          if (!target) {
            return this.runtime.fail('not_found', `role ${role} was not found`, {
              what: 'role',
              reference: role,
            });
          }
          return {
            ...found,
            roles: found.roles.map((one) => (one.id === role ? withKinds(one, kinds) : one)),
          };
        });
        this.reroute(team);
        return changed;
      },
      'teams.suggestions': ({ team }) => {
        this.team(team);
        const since = this.runtime.now() - WEEK_MS;
        return structuredClone(
          this.cards.filter(
            (card) =>
              card.team === team &&
              (card.state === 'open' || Date.parse(card.decidedAt ?? card.createdAt) >= since),
          ),
        );
      },
      'teams.actOnSuggestion': ({ suggestion, apply }) => {
        const card = this.cards.find((one) => one.id === suggestion);
        if (!card) return this.runtime.fail('not_found', `suggestion ${suggestion} was not found`);
        if (card.state !== 'open') {
          return this.runtime.fail('conflict', 'the suggestion was already decided', {
            suggestion,
            reason: 'decided',
          });
        }
        if (apply) this.apply(card);
        const decided = this.decide(card, apply ? 'applied' : 'dismissed');
        if (apply) this.reroute(card.team);
        return structuredClone(decided);
      },
      'teams.placeTask': ({ job: id, role, worker, pin }) => {
        const job = teamOf(this.runtime).jobOf(id);
        if (!job?.place?.team || job.place.isLegacy) {
          return this.runtime.fail('not_found', `task ${id} was not found`, { reference: id });
        }
        if (RUNNING.has(job.state)) {
          this.runtime.fail('invalid_request', 'the task is running; pause or cancel it first', {
            reason: 'task_running',
          });
        }
        if (!MOVABLE.has(job.state)) {
          this.runtime.fail(
            'invalid_request',
            'only a task that waits, paused or failed can go to someone else',
            { reason: 'task_not_movable' },
          );
        }
        if (pin && !worker) {
          this.runtime.fail('invalid_request', 'pin a task to a member', {
            reason: 'pin_without_worker',
          });
        }
        const team = this.team(job.place.team);
        if (!role && !worker) {
          // Unpinned: dispatch places it again, from the start; one without a kind stays in its
          // role, as the daemon leaves it.
          const routed = this.route(
            team,
            {
              role: job.place.work?.kind ? undefined : job.place.role,
              work: job.place.work,
              goal: job.place.goal,
            },
            job,
          );
          const placed = this.place(
            job,
            typeof routed === 'string'
              ? {
                  role: job.place.role ?? '',
                  placement: {
                    step: 'named',
                    role: job.place.role,
                    at: this.runtime.timestamp(),
                  },
                }
              : routed,
          );
          this.settle(team.id, [job.id]);
          return placed;
        }
        const target = this.roleOf(team, role ?? job.place.role ?? '');
        if (!target || target.id === LEAD) {
          return this.runtime.fail('not_found', `role ${role} was not found`, {
            what: 'role',
            reference: role ?? '',
          });
        }
        const member = worker
          ? target.members.find((one) => keyOf(one.worker) === keyOf(worker))
          : undefined;
        if (worker && !member) {
          this.runtime.fail('invalid_request', "that worker is not a member of the task's role", {
            reason: 'not_in_role',
          });
        }
        const engine = job.place.work?.engine;
        if (worker && engine && this.engineOf(worker) !== engine) {
          this.runtime.fail('invalid_request', `the task asks for ${engine}`, {
            reason: 'engine_mismatch',
          });
        }
        // Handed to it now, not pinned: as `team.reassign {to}`, it must be able to take it.
        if (worker && !pin) {
          const why = this.host.refusal(
            { ...job, place: { ...job.place, role: target.id } },
            worker,
          );
          if (why) this.runtime.fail('invalid_request', why.message, { reason: why.reason });
        }
        const placement: TeamPlacement = {
          step: 'owner',
          role: target.id,
          ...(job.place.work?.kind ? { kind: job.place.work.kind } : {}),
          ...(member ? { worker: { worker: member.worker, name: member.name } } : {}),
          ...(pin ? { isPinned: true } : {}),
          at: this.runtime.timestamp(),
        };
        const waiting: TeamWaiting | undefined =
          job.state === 'queued' ? { reason: 'workers_busy' } : job.waiting;
        const placed = this.place(job, { role: target.id, placement, waiting });
        this.settle(team.id, [job.id]);
        return placed;
      },
    } satisfies { [M in DispatchMethod]: Handler<M> };
  }

  /** Every account (first) and agent on this computer, members or not. */
  profiles(): TeamWorkerProfile[] {
    const accounts = this.runtime.state.instances.map((entry) =>
      this.profileOf(
        { account: entry.instance.id },
        entry.instance.name,
        'claude',
        undefined,
        entry.instance.buildPlace === 'host',
      ),
    );
    const agents = this.agents().map((agent) =>
      this.profileOf({ agent: agent.id }, agent.name, engineOfAgent(agent.kind), agent.model),
    );
    return [...accounts, ...agents];
  }

  /** Usage left as the scheduler scores it: an account's reading, an agent's recent limits. */
  quotaOf(view: TeamWorkerView): TeamQuotaEstimate {
    if ('agent' in view.worker) return sampleAgentQuota(view.worker.agent, this.runtime.now());
    const now = this.runtime.now();
    const used = (view.windows ?? [])
      .filter((window) => !window.resetsAt || Date.parse(window.resetsAt) > now)
      .flatMap((window) => (window.usedPercent === undefined ? [] : [window.usedPercent]));
    if (used.length === 0) return { leftPercent: 80, basis: 'unknown', limitsThisWeek: 0 };
    return {
      leftPercent: Math.max(0, 100 - Math.max(...used)),
      basis: 'reading',
      limitsThisWeek: 0,
    };
  }

  /**
   * The fallback chain for a new task (`route_tasks`): the role it names when that has members
   * who fit, a role covering its kind, one covering a related kind, a member borrowed from
   * another role, and otherwise a card for the person. A string is the refusal.
   */
  route(
    team: Team,
    ask: { role?: string; work?: TeamWork; goal?: string },
    job?: TeamJob,
  ): Routed | string {
    const at = this.runtime.timestamp();
    const engine = ask.work?.engine;
    let kind = ask.work?.kind;
    let fromRole: string | undefined;
    if (ask.role !== undefined) {
      const named = this.roleOf(team, ask.role);
      if (!named || named.id === LEAD) return 'each task names one of the team’s roles';
      if (this.fits(named, engine).length > 0) {
        return {
          role: named.id,
          placement: { step: 'named', role: named.id, ...(kind ? { kind } : {}), at },
          waiting: { reason: 'workers_busy' },
        };
      }
      fromRole = named.id;
      kind = kind ?? kindsOf(named)[0];
      if (!kind) return this.needsOwner(team, ask.goal, undefined, fromRole, engine, job);
    }
    if (!kind) return 'give the task a kind, or name its role';
    const from = fromRole ? { fromRole } : {};
    const covering = this.covering(team, kind, engine)[0];
    if (covering) {
      return {
        role: covering.id,
        placement: { step: 'role', role: covering.id, kind, ...from, at },
        waiting: { reason: 'workers_busy' },
      };
    }
    for (const related of RELATED_KINDS[kind]) {
      const near = this.covering(team, related, engine)[0];
      if (near) {
        return {
          role: near.id,
          placement: { step: 'related_role', role: near.id, kind, ...from, at },
          waiting: { reason: 'workers_busy' },
        };
      }
    }
    const lent = policyOf(team).allowBorrowing ? this.borrowable(team, kind, engine)[0] : undefined;
    if (lent) {
      return {
        role: lent.role,
        placement: { step: 'borrowed', role: lent.role, kind, worker: lent.worker, ...from, at },
        waiting: { reason: 'workers_busy' },
      };
    }
    return this.needsOwner(team, ask.goal, kind, fromRole, engine, job);
  }

  /** A task made or routed again takes what routing said, and the cards follow. */
  place(job: TeamJob, routed: Routed): TeamJob {
    const place = job.place;
    if (!place) return job;
    const isWaiting = job.state === 'queued' || job.state === 'changes_requested';
    return teamOf(this.runtime).changeJob(job.id, {
      place: { ...place, role: routed.role, placement: routed.placement },
      ...(isWaiting && routed.waiting ? { waiting: routed.waiting } : {}),
    });
  }

  /**
   * The team changed (members, kinds, policy, a card applied): every task waiting on the
   * person goes through the chain again, and leaves the cards it no longer waits on.
   */
  reroute(teamId: string): void {
    const team = this.host.teams().find((one) => one.id === teamId);
    if (!team) return;
    const waiting = teamOf(this.runtime)
      .allJobs()
      .filter(
        (job) =>
          job.place?.team === teamId &&
          job.place.placement?.step === 'needs_owner' &&
          !ENDED.has(job.state),
      );
    for (const job of waiting) {
      const before = job.place?.placement?.suggestion;
      // A task without a kind goes back to the role it named, as the daemon does.
      const named = job.place?.work?.kind ? undefined : job.place?.placement?.fromRole;
      const routed = this.route(
        team,
        { role: named, work: job.place?.work, goal: job.place?.goal },
        job,
      );
      if (typeof routed === 'string') continue;
      if (routed.placement.step === 'needs_owner' && routed.placement.suggestion === before) {
        continue;
      }
      this.place(job, routed);
      if (routed.placement.step !== 'needs_owner') {
        this.host.addActivity(teamId, {
          at: this.runtime.timestamp(),
          role: routed.role,
          job: job.id,
          ...(job.place?.goal ? { goal: job.place.goal } : {}),
          what: {
            kind: 'rerouted',
            // The role it left, only when it left one: a card applied starts it where it waited.
            ...(job.place?.role && job.place.role !== routed.role ? { from: job.place.role } : {}),
            step: routed.placement.step,
          },
        });
      }
      this.settle(teamId, [job.id]);
    }
  }

  /** A task made waiting on a card joins the card's tasks. */
  adopt(job: TeamJob): void {
    const card = this.cards.find((one) => one.id === job.place?.placement?.suggestion);
    if (card && !card.jobs.includes(job.id)) {
      this.replaceCard({ ...card, jobs: [...card.jobs, job.id] });
    }
  }

  /** Tasks moved on: each leaves the open cards it no longer waits on; one left empty is obsolete. */
  settle(team: string, jobs: readonly string[]): void {
    const current = (id: string) => teamOf(this.runtime).jobOf(id)?.place?.placement?.suggestion;
    for (const card of this.cards) {
      if (card.team !== team || card.state !== 'open') continue;
      const left = card.jobs.filter((id) => !jobs.includes(id) || current(id) === card.id);
      if (left.length === card.jobs.length) continue;
      this.replaceCard(
        left.length === 0
          ? { ...card, jobs: [], state: 'obsolete', decidedAt: this.runtime.timestamp() }
          : { ...card, jobs: left },
      );
    }
  }

  private get runtime(): MockRuntime {
    return this.host.runtime;
  }

  private team(id: string): Team {
    return (
      this.host.teams().find((one) => one.id === id) ??
      this.runtime.fail('not_found', `team ${id} was not found`, { what: 'team', reference: id })
    );
  }

  private roleOf(team: Team, role: string): TeamRole | undefined {
    return team.roles.find((one) => one.id === role || one.name === role);
  }

  private agents(): HostAgent[] {
    return teamOf(this.runtime).hostAgents();
  }

  private profileOf(
    worker: TeamMemberRef,
    name: string,
    engine: WorkerEngine,
    model: string | undefined,
    buildsHere = false,
  ): TeamWorkerProfile {
    const kind = classOf(engine, model);
    const custom = this.custom.get(keyOf(worker));
    const runsOn = 'account' in worker ? 'linux' : 'mac';
    return {
      worker,
      name,
      engine,
      class: kind,
      strengths: [...(custom?.strengths ?? CLASS_DEFAULTS[kind].strengths)],
      cost: custom?.cost ?? CLASS_DEFAULTS[kind].cost,
      runsOn,
      platforms: buildsHere && runsOn === 'linux' ? ['linux', 'mac'] : [runsOn],
      ...(custom ? { custom: structuredClone(custom) } : {}),
    };
  }

  private engineOf(worker: TeamMemberRef): WorkerEngine {
    if ('account' in worker) return 'claude';
    return engineOfAgent(this.agents().find((one) => one.id === worker.agent)?.kind);
  }

  /** What a member is strong at in a role: the person's own, else the model it runs there. */
  private strengthsIn(role: TeamRole, member: TeamRole['members'][number]): WorkKind[] {
    const custom = this.custom.get(keyOf(member.worker));
    if (custom?.strengths) return custom.strengths;
    const engine = this.engineOf(member.worker);
    const agentModel =
      'agent' in member.worker
        ? this.agents().find((one) => 'agent' in member.worker && one.id === member.worker.agent)
            ?.model
        : undefined;
    const takesRole = engine === 'claude';
    const model = member.model ?? (takesRole ? role.model : undefined) ?? agentModel;
    return [...CLASS_DEFAULTS[classOf(engine, model)].strengths];
  }

  /** The members of a role who fit a task for good: its engine, when it names one. */
  private fits(role: TeamRole, engine: WorkerEngine | undefined) {
    return role.members.filter((member) => !engine || this.engineOf(member.worker) === engine);
  }

  /** Roles covering `kind` with members who fit, by the role tie rule. */
  private covering(team: Team, kind: WorkKind, engine?: WorkerEngine, needsMembers = true) {
    return team.roles
      .map((role, index) => ({ role, index, kinds: kindsOf(role) }))
      .filter(
        ({ role, kinds }) =>
          role.id !== LEAD &&
          kinds.includes(kind) &&
          (!needsMembers || this.fits(role, engine).length > 0),
      )
      .sort(
        (first, second) =>
          first.kinds.indexOf(kind) - second.kinds.indexOf(kind) ||
          first.kinds.length - second.kinds.length ||
          first.index - second.index,
      )
      .map(({ role }) => role);
  }

  /** Members of any role able to do `kind` and with room there now. */
  private borrowable(
    team: Team,
    kind: WorkKind,
    engine: WorkerEngine | undefined,
  ): { role: string; worker: TeamMemberName }[] {
    const jobs = teamOf(this.runtime).allJobs();
    const found: { role: string; worker: TeamMemberName }[] = [];
    for (const role of team.roles) {
      if (role.id === LEAD) continue;
      for (const member of this.fits(role, engine)) {
        if (!this.strengthsIn(role, member).includes(kind)) continue;
        const running = jobs.filter(
          (job) =>
            job.place?.team === team.id &&
            job.place.role === role.id &&
            RUNNING.has(job.state) &&
            jobWorker(job) === keyOf(member.worker),
        ).length;
        if (running < member.concurrency) {
          found.push({ role: role.id, worker: { worker: member.worker, name: member.name } });
        }
      }
    }
    return found;
  }

  /** Step 5: the task waits in the role the card would fill, and the card says what to do. */
  private needsOwner(
    team: Team,
    goal: string | undefined,
    kind: WorkKind | undefined,
    fromRole: string | undefined,
    engine: WorkerEngine | undefined,
    job?: TeamJob,
  ): Routed {
    const action = this.suggestFor(team, kind, fromRole, engine);
    const role =
      action.type === 'addMember' || action.type === 'addKind'
        ? action.role
        : action.type === 'addRole'
          ? action.preset
          : action.type === 'openLineup'
            ? (action.role ?? fromRole ?? '')
            : (fromRole ?? this.covering(team, kind ?? 'chores', engine, false)[0]?.id ?? '');
    const card = this.suggest(team.id, goal, kind, job ? [job.id] : [], action);
    return {
      role,
      placement: {
        step: 'needs_owner',
        role,
        ...(fromRole ? { fromRole } : {}),
        ...(kind ? { kind } : {}),
        suggestion: card.id,
        at: this.runtime.timestamp(),
      },
      waiting: { reason: 'needs_owner' },
    };
  }

  /** Which card to show (`SuggestionAsk`), the daemon's choice in short. */
  private suggestFor(
    team: Team,
    kind: WorkKind | undefined,
    fromRole: string | undefined,
    engine: WorkerEngine | undefined,
  ): TeamSuggestionAction {
    const covering = kind ? this.covering(team, kind, engine, false)[0] : undefined;
    const target = covering?.id ?? (kind ? undefined : fromRole);
    const candidate = this.candidate(team, kind, engine, target);
    let action: TeamSuggestionAction;
    if (target) {
      action = candidate
        ? { type: 'addMember', role: target, worker: candidate }
        : { type: 'openLineup', role: target };
    } else {
      const preset = PRESETS.find((one) => kind && PRESET_KINDS[one].includes(kind));
      const present = preset ? team.roles.find((role) => role.preset === preset) : undefined;
      const staffed = team.roles.filter((role) => role.id !== LEAD && role.members.length > 0);
      if (preset && !present) {
        action = { type: 'addRole', preset, ...(candidate ? { worker: candidate } : {}) };
      } else if (kind && staffed.length > 0) {
        const near = RELATED_KINDS[kind]
          .flatMap((related) => this.covering(team, related))
          .find((role) => role.members.length > 0);
        action = { type: 'addKind', role: (near ?? staffed[0])?.id ?? '', kind };
      } else {
        action = { type: 'openLineup', ...(preset ? { role: preset } : {}) };
      }
    }
    const canBorrow = kind ? this.borrowable(team, kind, engine).length > 0 : false;
    if (action.type === 'openLineup' && !policyOf(team).allowBorrowing && canBorrow) {
      return { type: 'allowBorrowing' };
    }
    return action;
  }

  /** Who the card offers: strong at the kind and of its engine, not in the role yet, cheapest. */
  private candidate(
    team: Team,
    kind: WorkKind | undefined,
    engine: WorkerEngine | undefined,
    role: string | undefined,
  ): TeamMemberName | undefined {
    const inRole = new Set(
      (team.roles.find((one) => one.id === role)?.members ?? []).map((one) => keyOf(one.worker)),
    );
    const cost = { low: 0, medium: 1, high: 2 } as const;
    const strong = this.profiles()
      .filter((one) => (kind ? one.strengths.includes(kind) : false))
      .filter((one) => !engine || one.engine === engine)
      .sort(
        (first, second) =>
          Number(inRole.has(keyOf(first.worker))) - Number(inRole.has(keyOf(second.worker))) ||
          cost[first.cost] - cost[second.cost] ||
          first.name.localeCompare(second.name),
      )[0];
    const fallback =
      strong ??
      this.profiles().find((one) => 'account' in one.worker && !inRole.has(keyOf(one.worker))) ??
      this.profiles().find((one) => !inRole.has(keyOf(one.worker)));
    return fallback ? { worker: fallback.worker, name: fallback.name } : undefined;
  }

  /** One card per team, goal and action: a later task joins it, even one put aside lately. */
  private suggest(
    team: string,
    goal: string | undefined,
    kind: WorkKind | undefined,
    jobs: readonly string[],
    action: TeamSuggestionAction,
  ): TeamSuggestion {
    const since = this.runtime.now() - WEEK_MS;
    const same = this.cards.find(
      (card) =>
        card.team === team &&
        card.goal === goal &&
        sameAction(card.action, action) &&
        (card.state === 'open' ||
          (card.state === 'dismissed' && Date.parse(card.decidedAt ?? '') >= since)),
    );
    if (same) {
      const joined = { ...same, jobs: [...new Set([...same.jobs, ...jobs])] };
      this.replaceCard(joined);
      return joined;
    }
    let id = '';
    do {
      id = 's';
      for (let index = 0; index < 5; index += 1) {
        id += LETTERS[Math.floor(Math.random() * LETTERS.length)];
      }
    } while (this.cards.some((card) => card.id === id));
    const card: TeamSuggestion = {
      id,
      team,
      ...(goal ? { goal } : {}),
      ...(kind ? { kind } : {}),
      jobs: [...jobs],
      action,
      state: 'open',
      createdAt: this.runtime.timestamp(),
    };
    this.cards.push(card);
    this.runtime.emit({ event: 'teams.suggestion', data: structuredClone(card) });
    this.host.addActivity(team, {
      at: card.createdAt,
      ...(goal ? { goal } : {}),
      ...(jobs[0] ? { job: jobs[0] } : {}),
      what: { kind: 'suggested', suggestion: id, action },
    });
    return card;
  }

  /** What applying a card does to its team. */
  private apply(card: TeamSuggestion): void {
    const { action } = card;
    // The member a card would add must still be on this computer.
    const named = 'worker' in action ? action.worker : undefined;
    if (named && !this.profiles().some((one) => keyOf(one.worker) === keyOf(named.worker))) {
      this.runtime.fail('not_found', `${named.name} is no longer on this computer`, {
        what: 'member',
        reference: named.name,
        reason: 'member_gone',
      });
    }
    switch (action.type) {
      case 'addMember':
        this.host.edit(card.team, (team) => ({
          ...team,
          roles: team.roles.map((role) =>
            role.id === action.role && !role.members.some((one) => sameWorker(one, action.worker))
              ? { ...role, members: [...role.members, joined(action.worker)] }
              : role,
          ),
        }));
        return;
      case 'addRole':
        this.host.edit(card.team, (team) => {
          if (team.roles.some((role) => role.id === action.preset)) return team;
          const role: TeamRole = {
            id: action.preset,
            preset: action.preset,
            avatar: presetAvatar(action.preset),
            rules: {},
            kinds: [...PRESET_KINDS[action.preset]],
            members: action.worker ? [joined(action.worker)] : [],
          };
          return { ...team, roles: [...team.roles, role] };
        });
        return;
      case 'addKind':
        this.host.edit(card.team, (team) => ({
          ...team,
          roles: team.roles.map((role) =>
            role.id === action.role && !kindsOf(role).includes(action.kind)
              ? withKinds(role, [...kindsOf(role), action.kind])
              : role,
          ),
        }));
        return;
      case 'allowBorrowing':
        this.host.edit(card.team, (team) => ({
          ...team,
          dispatch: { ...policyOf(team), allowBorrowing: true },
        }));
        return;
      case 'openLineup':
        return;
    }
  }

  private decide(card: TeamSuggestion, state: 'applied' | 'dismissed'): TeamSuggestion {
    const decided = { ...card, state, decidedAt: this.runtime.timestamp() };
    this.replaceCard(decided);
    return decided;
  }

  private replaceCard(card: TeamSuggestion): void {
    this.cards = this.cards.map((one) => (one.id === card.id ? card : one));
    this.runtime.emit({ event: 'teams.suggestion', data: structuredClone(card) });
  }

  private checkKinds(field: string, kinds: readonly WorkKind[]): void {
    if (new Set(kinds).size !== kinds.length) {
      this.runtime.fail('invalid_request', `${field} names a kind twice`, {
        field,
        reason: 'repeated',
      });
    }
  }
}

/** The policy fields a call gave, left out when it did not. */
function stripped<T extends object>(fields: T): Partial<T> {
  return Object.fromEntries(
    Object.entries(fields).filter(([, value]) => value !== undefined),
  ) as Partial<T>;
}

/** A role with its kinds set, or back to its preset's (`kinds` left out). */
export function withKinds(role: TeamRole, kinds: readonly WorkKind[] | undefined): TeamRole {
  const { kinds: _, hasOwnKinds: __, ...rest } = role;
  if (kinds === undefined) {
    const preset = presetKindsOf(role);
    return preset.length > 0 ? { ...rest, kinds: preset } : rest;
  }
  return kinds.length > 0
    ? { ...rest, kinds: [...kinds], hasOwnKinds: true }
    : {
        ...rest,
        hasOwnKinds: true,
      };
}

function sameWorker(member: { worker: TeamMemberRef }, other: TeamMemberName): boolean {
  return keyOf(member.worker) === keyOf(other.worker);
}

/** A worker as a card adds it: last in the role, one task at a time. */
function joined(who: TeamMemberName): TeamRole['members'][number] {
  return { worker: who.worker, name: who.name, concurrency: 1, running: 0 };
}

/** A team as a new daemon sends it: its policy and each role's kinds. */
export function withDispatch(team: Team): Team {
  return {
    ...team,
    dispatch: team.dispatch ?? { ...DEFAULT_POLICY },
    roles: team.roles.map((role) =>
      role.kinds || role.hasOwnKinds || !role.preset ? role : withKinds(role, undefined),
    ),
  };
}
