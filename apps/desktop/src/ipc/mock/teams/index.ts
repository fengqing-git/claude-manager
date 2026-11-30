// The role-based teams' methods as the daemon answers them (docs/role-teams.md), on the sample
// data of `samples.ts`. Tasks live in the collaboration mock (`teamOf`), so the board, the
// member view and the live transcripts see the same tasks as `team.jobs`; the goals live in
// `goals.ts` and the role tasks' scheduling in `roleWork.ts`.
import { EFFORTS } from '@/features/claudeChat/modelCatalog';
import { ROLE_MODELS } from '@/features/teams/settings/roles/roleLine';
import type { Methods } from '../../methods';
import type {
  Team,
  TeamActivity,
  TeamGoal,
  TeamHandoverCause,
  TeamJob,
  TeamMemberRef,
  TeamMemberSetting,
  TeamMemory,
  TeamRole,
  TeamWorkerView,
} from '../../types';
import { ids } from '../fixtures';
import type { MockRuntime } from '../runtime';
import { teamOf } from '../team';
import { teamsChecksOf } from './checks';
import { MockDispatch, withDispatch } from './dispatch';
import {
  dispatchIds,
  sampleDispatchActivity,
  sampleDispatchJobs,
  withPlacement,
} from './dispatchSamples';
import { MockGoals } from './goals';
import { MockIntegrations } from './integration';
import {
  sampleIntegrationActivity,
  sampleIntegrationHistory,
  sampleIntegrations,
} from './integrationRecords';
import {
  integrationIds,
  sampleIntegrationGoal,
  sampleIntegrationJobs,
  withMerge,
} from './integrationSamples';
import { leadChatsOf } from './leadChats';
import { MockLearning } from './learning';
import {
  learningIds,
  sampleBudgetJob,
  sampleLearningGoal,
  sampleLearningHistory,
  sampleLearningIntegration,
  sampleLearningJobs,
  sampleLearningMatrix,
  sampleOutcomeRecords,
  WORK_USED_TODAY,
} from './learningSamples';
import { MockRoleWork } from './roleWork';
import {
  account,
  agent,
  goalIds,
  liveActivity,
  sampleActivity,
  sampleGoals,
  sampleHandoff,
  sampleMemory,
  sampleRelated,
  sampleRoleJobs,
  sampleTeams,
  sampleWorkers,
  teamIds,
} from './samples';

/** How often the preview's feed gets a line. */
const LIVE_STEP_MS = 14_000;

/** `?leadHandover=<seconds>`: the 桌面版 goal's lead hands over after that long. */
function leadHandoverFromUrl(): number | null {
  if (typeof window === 'undefined') return null;
  const value = Number(new URLSearchParams(window.location.search).get('leadHandover'));
  return Number.isFinite(value) && value > 0 ? value * 1000 : null;
}

type Handler<M extends keyof Methods> = (
  params: Methods[M]['params'],
) => Methods[M]['result'] | Promise<Methods[M]['result']>;

type TeamsMethod =
  | 'team.handoff'
  | 'team.related'
  | 'teams.list'
  | 'teams.create'
  | 'teams.update'
  | 'teams.delete'
  | 'teams.addRole'
  | 'teams.updateRole'
  | 'teams.removeRole'
  | 'teams.moveRole'
  | 'teams.setRoleImage'
  | 'teams.roleImage'
  | 'teams.setMembers'
  | 'teams.memory'
  | 'teams.setMemory'
  | 'teams.createTasks'
  | 'teams.workers'
  | 'teams.holdWorker'
  | 'teams.activity'
  | 'teams.goals'
  | 'teams.startGoal'
  | 'teams.openGoal'
  | 'teams.updateGoal'
  | 'teams.profiles'
  | 'teams.setProfile'
  | 'teams.setDispatchPolicy'
  | 'teams.setRoleKinds'
  | 'teams.suggestions'
  | 'teams.actOnSuggestion'
  | 'teams.placeTask'
  | 'teams.integrations'
  | 'teams.landGoal'
  | 'teams.retryMerge'
  | 'teams.goalMatrices'
  | 'teams.setGoalMatrix'
  | 'teams.outcomes';

const LETTERS = 'abcdefghijklmnopqrstuvwxyz0123456789';
const RUNNING_STATES: ReadonlySet<string> = new Set(['starting', 'working', 'pausing']);
/** The longest picture `teams.setRoleImage` takes: 10 MiB once decoded from base64. */
const MAX_IMAGE_CHARS = Math.ceil((10 * 1024 * 1024) / 3) * 4 + 4;
const MAX_ROLE_MEMBERS = 32;
const MAX_MEMBER_CONCURRENCY = 1024;
const MAX_ACTIVITY_PAGE = 200;
/** What the server says while it pauses the daemon's chat engine, unless a test says otherwise. */
const ENGINE_PAUSE_WORDS = 'maintenance until 03:00 UTC';
/** Lines the daemon refuses to keep in a team's memory (a key, a token, a password). */
const SECRET =
  /-----BEGIN [A-Z ]*PRIVATE KEY-----|\b(sk-[A-Za-z0-9_-]{20,}|gh[pousr]_[A-Za-z0-9]{20,}|AKIA[0-9A-Z]{16})\b|password\s*[:=]\s*\S+/i;
/** A 1×1 PNG, the picture every uploaded role avatar shows in the preview. */
const PIXEL =
  'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z/C/HgAGgwJ/lK3Q6wAAAABJRU5ErkJggg==';

function shortId(prefix: string, taken: (id: string) => boolean, length = 5): string {
  for (;;) {
    let id = prefix;
    for (let index = 0; index < length; index += 1) {
      id += LETTERS[Math.floor(Math.random() * LETTERS.length)];
    }
    if (!taken(id)) return id;
  }
}

function keyOf(worker: TeamMemberRef): string {
  return 'account' in worker ? `account:${worker.account}` : `agent:${worker.agent}`;
}

interface Choice {
  model?: string;
  effort?: string;
}

/** A member's own model and effort in a role; empty follows the role. */
function choiceOf(member: TeamMemberSetting): Choice {
  const model = member.model?.trim();
  const effort = member.effort?.trim();
  return { ...(model ? { model } : {}), ...(effort ? { effort } : {}) };
}

export class MockTeams {
  private teams: Team[];
  private readonly goals: MockGoals;
  private readonly roles: MockRoleWork;
  private readonly dispatch: MockDispatch;
  private readonly integrations: MockIntegrations;
  private readonly learning: MockLearning;
  private readonly memories = new Map<string, TeamMemory>();
  private readonly activities = new Map<string, TeamActivity[]>();
  private readonly images = new Map<string, string>();
  private readonly held = new Set<string>();

  constructor(private readonly runtime: MockRuntime) {
    const now = runtime.now();
    this.teams = sampleTeams(now);
    this.goals = new MockGoals(
      {
        runtime,
        team: (id) => this.team(id),
        findTeam: (id) => this.teams.find((team) => team.id === id),
        isHeld: (key) => this.held.has(key),
        isSignedOut: (key) => this.signedOut().has(key),
        addActivity: (team, entry) => this.addActivity(team, entry),
        leadsChanged: (team) => {
          const found = this.teams.find((one) => one.id === team);
          if (found) this.changed(found);
          // The goals each account leads, and its lead place's running count, follow.
          this.runtime.emit({ event: 'teams.workers', data: structuredClone(this.workers()) });
        },
      },
      sampleGoals(now),
    );
    this.roles = new MockRoleWork({
      runtime,
      teams: () => this.teams,
      workers: () => this.workers(),
      addActivity: (team, entry) => this.addActivity(team, entry),
      budgetWait: (team) => this.learning.budgetWait(team),
    });
    this.dispatch = new MockDispatch({
      runtime,
      teams: () => this.teams,
      edit: (id, change) => this.edit(id, change),
      workers: () => this.workers(),
      addActivity: (team, entry) => this.addActivity(team, entry),
      refusal: (job, to) => this.roles.refusal(job, to),
    });
    this.integrations = new MockIntegrations({
      runtime,
      teams: () => this.teams,
      jobs: () => this.jobs(),
      changeJob: (id, patch) => this.changeJob(id, patch),
      addActivity: (team, entry) => this.addActivity(team, entry),
    });
    this.learning = new MockLearning({
      runtime,
      teams: () => this.teams,
      goals: () => this.goals.all(),
      jobs: () => this.jobs(),
      profiles: () => this.dispatch.profiles(),
      checks: (team, folder) => {
        const projects = teamsChecksOf(runtime).projectsOf(team);
        const holding = projects
          .filter((one) => folder === one.folder || folder.startsWith(`${one.folder}/`))
          .sort((first, second) => second.folder.length - first.folder.length)[0];
        return holding?.checks ?? [];
      },
      integrations: this.integrations,
      addActivity: (team, entry) => this.addActivity(team, entry),
    });
    teamOf(runtime).useRoleMembers({
      refusal: (job, to) => this.roles.refusal(job, to),
      leadOf: (job) => this.goals.leadAt(job.place?.goal, job.createdAt),
    });
    for (const team of this.teams) this.memories.set(team.id, sampleMemory(team.id, now));
    this.activities.set(this.teams[0]?.id ?? '', sampleActivity(now));
    this.followJobs();
    this.followSignIns();
    if (runtime.options.live) {
      this.seedDispatchSamples(false);
      this.seedIntegrationSamples(false);
      this.seedLearningSamples(false);
      this.play();
    }
  }

  /** The browser preview: new lines join the feed now and then, and a lead may hand over. */
  private play(): void {
    const team = teamIds.app;
    liveActivity().forEach((entry, index) => {
      this.runtime.schedule(LIVE_STEP_MS * (index + 1), () =>
        this.addActivity(team, { ...entry, at: this.runtime.timestamp() }),
      );
    });
    // The integration task resolves its conflict, and the merge it held goes through.
    this.runtime.schedule(LIVE_STEP_MS * 3, () =>
      this.integrations.resolve(integrationIds.integrating),
    );
    const handover = leadHandoverFromUrl();
    if (handover !== null) this.runtime.schedule(handover, () => this.handOverLead(goalIds.scroll));
  }

  handlers() {
    return {
      'team.handoff': ({ job }) => sampleHandoff(this.job(job), this.runtime.now()),
      'team.related': ({ job }) => sampleRelated(this.job(job), this.jobs(), this.runtime.now()),
      'teams.list': () => structuredClone(this.teams.map((team) => this.withRunning(team))),
      'teams.create': ({ name, folders = [], withPresets = true }) => {
        if (name.trim() === '') {
          this.runtime.fail('invalid_request', 'name is empty', { field: 'name', reason: 'empty' });
        }
        const now = this.runtime.timestamp();
        const template = sampleTeams(this.runtime.now())[1];
        const roles = (template?.roles ?? [])
          .filter((role) => withPresets || role.id === 'lead')
          .map((role) => ({ ...role, members: [] }));
        const team: Team = {
          id: shortId('g', (id) => this.teams.some((other) => other.id === id)),
          name: name.trim(),
          folders,
          rules: { fiveHourSwitches: false, failuresSwitch: true, failuresBeforeSwitch: 3 },
          factoryRunning: true,
          roles,
          createdAt: now,
          updatedAt: now,
        };
        Object.assign(team, { dispatch: withDispatch(team).dispatch });
        this.teams = [...this.teams, team];
        this.memories.set(team.id, { team: team.id, text: '', revision: 0 });
        return this.changed(team);
      },
      'teams.update': ({ team, name, folders, rules, factoryRunning }) => {
        const changed = this.edit(team, (found) => ({
          ...found,
          ...(name === undefined ? {} : { name: name.trim() }),
          ...(folders === undefined ? {} : { folders }),
          ...(rules === undefined ? {} : { rules }),
          ...(factoryRunning === undefined ? {} : { factoryRunning }),
        }));
        this.roles.replan();
        return changed;
      },
      'teams.delete': async ({ team, cancel = false }) => {
        this.team(team);
        const jobs = this.jobs().filter((job) => job.place?.team === team);
        const tasks = jobs.filter((job) => RUNNING_STATES.has(job.state)).length;
        const goals = this.goals
          .all()
          .filter((goal) => goal.team === team && this.goals.isRunning(goal)).length;
        if ((tasks > 0 || goals > 0) && !cancel) {
          this.runtime.fail('busy', 'the team has tasks or main conversations running', {
            tasks: String(tasks),
            goals: String(goals),
          });
        }
        if (cancel) this.goals.endTeam(team);
        const answer = await teamOf(this.runtime).deleteJobs(
          jobs.map((job) => job.id),
          cancel,
        );
        const [refused] = answer.refused;
        if (refused) {
          this.runtime.fail('busy', `a task of the team could not be deleted: ${refused.message}`, {
            job: refused.job,
          });
        }
        this.teams = this.teams.filter((other) => other.id !== team);
        this.goals.forgetTeam(team);
        this.runtime.emit({ event: 'teams.removed', data: { id: team } });
        return null;
      },
      'teams.addRole': ({ team, name, duty, avatar, model, effort, rules = {}, kinds, before }) =>
        this.edit(team, (found) => {
          if (kinds && new Set(kinds).size !== kinds.length) {
            this.runtime.fail('invalid_request', 'kinds names a kind twice', {
              field: 'kinds',
              reason: 'repeated',
            });
          }
          const role: TeamRole = {
            id: shortId('r', (id) => found.roles.some((other) => other.id === id)),
            name: name.trim(),
            duty,
            avatar,
            model,
            effort,
            rules,
            ...(kinds && kinds.length > 0 ? { kinds, hasOwnKinds: true } : {}),
            members: [],
          };
          const roles = [...found.roles];
          roles.splice(this.position(roles, before), 0, role);
          return { ...found, roles };
        }),
      'teams.updateRole': ({ team, role, name, duty, avatar, model, effort, rules = {} }) => {
        const changed = this.editRole(team, role, (found) => {
          if (!found.preset && (name === undefined || duty === undefined)) {
            this.runtime.fail(
              'invalid_request',
              'a role you added keeps a name and a duty of its own',
              { reason: 'custom_role_needs_text' },
            );
          }
          return { ...found, name, duty, avatar, model, effort, rules };
        });
        // A picture replaced by an icon or a monogram is gone.
        if (avatar.kind !== 'image') this.images.delete(`${team}/${role}`);
        return changed;
      },
      'teams.removeRole': ({ team, role }) => {
        if (role === 'lead') {
          this.runtime.fail('invalid_request', '監工 stays in every team', { reason: 'lead_role' });
        }
        const unfinished = this.jobs().filter(
          (job) =>
            job.place?.team === team &&
            job.place.role === role &&
            !['done', 'failed', 'cancelled'].includes(job.state),
        ).length;
        if (unfinished > 0) {
          this.runtime.fail('invalid_request', 'the role has unfinished tasks', {
            reason: 'role_in_use',
            tasks: String(unfinished),
          });
        }
        const changed = this.edit(team, (found) => {
          this.role(found, role);
          return { ...found, roles: found.roles.filter((other) => other.id !== role) };
        });
        this.images.delete(`${team}/${role}`);
        return changed;
      },
      'teams.moveRole': ({ team, role, before }) => {
        if (role === 'lead') {
          this.runtime.fail('invalid_request', '監工 is always first', { reason: 'lead_role' });
        }
        return this.edit(team, (found) => {
          const moving = this.role(found, role);
          if (before === role) return found;
          const rest = found.roles.filter((other) => other.id !== role);
          rest.splice(this.position(rest, before), 0, moving);
          return { ...found, roles: rest };
        });
      },
      'teams.setRoleImage': ({ team, role, image }) => {
        if (image.length > MAX_IMAGE_CHARS) {
          this.runtime.fail('avatar_invalid', 'the picture is larger than 10 MB', {
            field: 'image',
          });
        }
        this.role(this.team(team), role);
        const version = Math.random().toString(16).slice(2, 18).padEnd(16, '0');
        this.images.set(`${team}/${role}`, version);
        return this.editRole(team, role, (found) => ({
          ...found,
          avatar: { kind: 'image', version },
        }));
      },
      'teams.roleImage': ({ team, role }) => {
        const found = this.role(this.team(team), role);
        const version = this.images.get(`${team}/${role}`);
        return found.avatar.kind === 'image' && version ? { version, dataUrl: PIXEL } : null;
      },
      'teams.setMembers': ({ team, role, members }) => {
        if (members.length > MAX_ROLE_MEMBERS) {
          this.runtime.fail('invalid_request', `a role has at most ${MAX_ROLE_MEMBERS} members`, {
            reason: 'too_many_members',
            limit: String(MAX_ROLE_MEMBERS),
          });
        }
        const seen = new Set<string>();
        const before = this.role(this.team(team), role).members;
        for (const one of members) {
          if (one.concurrency < 1 || one.concurrency > MAX_MEMBER_CONCURRENCY) {
            this.runtime.fail('invalid_request', `concurrency is 1 to ${MAX_MEMBER_CONCURRENCY}`, {
              field: 'concurrency',
            });
          }
          if (role === 'lead' && 'agent' in one.worker) {
            this.runtime.fail(
              'invalid_request',
              'only accounts can be 監工: they take the main conversation over',
              { reason: 'agent_lead' },
            );
          }
          if (seen.has(keyOf(one.worker))) {
            this.runtime.fail('invalid_request', 'a worker is in a role at most once', {
              reason: 'duplicate_member',
              worker: keyOf(one.worker),
            });
          }
          seen.add(keyOf(one.worker));
          const kept = before.find((old) => keyOf(old.worker) === keyOf(one.worker));
          const chosen = choiceOf(one);
          if (kept?.model !== chosen.model || kept?.effort !== chosen.effort) {
            this.checkChoice(one.worker, chosen);
          }
        }
        const changed = this.editRole(team, role, (found) => ({
          ...found,
          members: members.map((one) => ({
            worker: one.worker,
            name:
              'account' in one.worker
                ? account(one.worker.account).name
                : agent(one.worker.agent).name,
            concurrency: one.concurrency,
            running:
              found.members.find((old) => keyOf(old.worker) === keyOf(one.worker))?.running ?? 0,
            ...choiceOf(one),
          })),
        }));
        this.goals.recheck();
        this.roles.replan();
        this.dispatch.reroute(team);
        return changed;
      },
      'teams.memory': ({ team }) => {
        this.team(team);
        return structuredClone(this.memories.get(team) ?? { team, text: '', revision: 0 });
      },
      'teams.setMemory': ({ team, text, revision }) => {
        this.team(team);
        const current = this.memories.get(team) ?? { team, text: '', revision: 0 };
        if (current.revision !== revision) {
          this.runtime.fail('conflict', 'the memory changed since it was read');
        }
        const line = text.split('\n').findIndex((one) => SECRET.test(one));
        if (line >= 0) {
          this.runtime.fail('invalid_request', 'a line looks like a secret', {
            reason: 'secret',
            line: String(line + 1),
          });
        }
        const next: TeamMemory = {
          team,
          text,
          revision: revision + 1,
          updatedAt: this.runtime.timestamp(),
          updatedBy: 'user',
        };
        this.memories.set(team, next);
        this.runtime.emit({ event: 'teams.memory', data: structuredClone(next) });
        return structuredClone(next);
      },
      'teams.createTasks': ({ team, goal, folder, tasks }) => {
        const found = this.team(team);
        const now = this.runtime.timestamp();
        // Every task is routed first: one that cannot be refuses the whole call.
        const routed = tasks.map((task) => {
          const placed = this.dispatch.route(found, { role: task.role, work: task.work, goal });
          return typeof placed === 'string' ? this.runtime.fail('invalid_request', placed) : placed;
        });
        const created = tasks.map((task, index) => {
          const route = routed[index] as Exclude<(typeof routed)[number], string>;
          const role = found.roles.find((other) => other.id === route.role);
          const id = shortId('t', (taken) => this.jobs().some((other) => other.id === taken), 4);
          const job: TeamJob = {
            id,
            leader: ids.personal,
            number: 0,
            priority: task.priority ?? 'normal',
            rank: Date.parse(now) * 1024 + index,
            folder,
            helperName: '',
            title: task.title,
            state: 'queued',
            branch: '',
            worktree: '',
            waiting:
              route.waiting ??
              (role && role.members.length > 0
                ? { reason: 'workers_busy' }
                : { reason: 'no_eligible_worker' }),
            place: {
              team,
              role: route.role,
              goal,
              ...(task.work ? { work: task.work } : {}),
              placement: route.placement,
            },
            createdAt: now,
            updatedAt: now,
          };
          teamOf(this.runtime).addJob(job);
          if (route.placement.step === 'needs_owner') this.dispatch.adopt(job);
          return structuredClone(job);
        });
        // As the daemon: one line for the whole call, by no member (`roles/create.rs`).
        this.addActivity(team, {
          at: now,
          ...(goal ? { goal } : {}),
          what: { kind: 'dispatched', count: created.length },
        });
        this.roles.replan();
        return created.map((job) => structuredClone(teamOf(this.runtime).jobOf(job.id) ?? job));
      },
      'teams.workers': () => this.workers(),
      'teams.holdWorker': ({ worker, isHeld }) => {
        const key = keyOf(worker);
        const isMember = this.teams.some((team) =>
          team.roles.some((role) => role.members.some((one) => keyOf(one.worker) === key)),
        );
        if (!isMember) return this.runtime.fail('not_found', 'that worker is in no team');
        if (isHeld) this.held.add(key);
        else this.held.delete(key);
        // Its goals and tasks go to the next member of their roles, or wait for it.
        this.goals.recheck();
        this.roles.replan();
        const views = this.workers();
        this.runtime.emit({ event: 'teams.workers', data: structuredClone(views) });
        const view = views.find((one) => keyOf(one.worker) === key);
        return view ?? this.runtime.fail('not_found', 'that worker is in no team');
      },
      'teams.activity': ({ team, before, limit = 50 }) => {
        this.team(team);
        const all = (this.activities.get(team) ?? []).filter(
          (entry) => before === undefined || entry.seq < before,
        );
        const entries = all.slice(-Math.min(Math.max(limit, 1), MAX_ACTIVITY_PAGE));
        return { team, entries: structuredClone(entries), hasEarlier: all.length > entries.length };
      },
      'teams.goals': ({ team }) => {
        this.team(team);
        return this.goals.ofTeam(team);
      },
      'teams.startGoal': (params) => this.goals.start(params),
      'teams.openGoal': ({ goal }) => this.goals.open(goal),
      'teams.updateGoal': (params) => this.goals.update(params),
      ...this.dispatch.handlers(),
      // The scheduler looks again at once: a budget raised lets the team's tasks start.
      'teams.setDispatchPolicy': (params) => {
        const changed = this.dispatch.handlers()['teams.setDispatchPolicy'](params);
        this.roles.replan();
        return changed;
      },
      ...this.integrations.handlers(),
      ...this.learning.handlers(),
    } satisfies { [M in TeamsMethod]: Handler<M> };
  }

  /**
   * The goal's lead reached a limit: the next 監工 member takes the same conversation up, the
   * goal says so, and the feed and the members' counts follow.
   */
  handOverLead(goal: string, cause: TeamHandoverCause = 'five_hour_limit'): TeamGoal {
    return this.goals.handOver(goal, cause);
  }

  /**
   * The server pauses the daemon's chat engine (`isChatEngineOff`), or lets it run again: every
   * goal waits for a lead meanwhile (`engine_paused`), and then goes on where it was, on its
   * lead, in the same session; a goal started meanwhile starts then.
   */
  pauseEngine(isPaused: boolean, words: string = ENGINE_PAUSE_WORDS): void {
    this.goals.pauseEngine(isPaused, words);
  }

  /** The goal's folder could not be given to its lead: it waits (`folder_not_shared`). */
  refuseGoalFolder(
    goal: string,
    why = "its shared folders do not hold the goal's folder; share it in the account's settings",
  ): TeamGoal {
    return this.goals.refuseFolder(goal, why);
  }

  /** The goal's lead Claude Code did not get ready in time: it waits (`claude_not_ready`). */
  claudeNotReady(goal: string): TeamGoal {
    return this.goals.notReady(goal);
  }

  /** The board's sample tasks, which a quiet mock leaves out unless a test asks for them. */
  seedSampleJobs(): void {
    const team = teamOf(this.runtime);
    const now = this.runtime.now();
    const known = new Set(team.allJobs().map((job) => job.id));
    for (const job of sampleRoleJobs(now).reverse()) {
      if (!known.has(job.id)) team.addJob(withPlacement(job, now));
    }
  }

  /**
   * Dispatch as the preview shows it: the tasks 監工 handed out by kind, their cards and their
   * lines in the feed. `withJobs` adds the tasks too, which the live mock already has.
   */
  seedDispatchSamples(withJobs = true): void {
    const now = this.runtime.now();
    if (withJobs) {
      const team = teamOf(this.runtime);
      const known = new Set(team.allJobs().map((job) => job.id));
      for (const job of sampleDispatchJobs(now).reverse()) {
        if (!known.has(job.id)) team.addJob(job);
      }
    }
    this.dispatch.seedCards();
    const app = teamIds.app;
    const lines = [...(this.activities.get(app) ?? []), ...sampleDispatchActivity(now)]
      .sort((first, second) => Date.parse(first.at) - Date.parse(second.at))
      .map((entry, index) => ({ ...entry, seq: index + 1 }));
    this.activities.set(app, lines);
  }

  /**
   * Large projects as the preview shows them (phase 2): 「桌面版多視窗」 mid-integration, a goal
   * whose final checks passed and one whose failed, with their tasks' merges, reviews and
   * escalations, history and feed. `withJobs` adds the tasks too, which the live mock already has.
   */
  seedIntegrationSamples(withJobs = true): void {
    const now = this.runtime.now();
    this.goals.add(sampleIntegrationGoal(now));
    const team = teamOf(this.runtime);
    if (withJobs) {
      const known = new Set(team.allJobs().map((job) => job.id));
      for (const job of sampleIntegrationJobs(now).reverse()) {
        if (!known.has(job.id)) team.addJob(job);
      }
      const released = team.jobOf(integrationIds.released);
      if (released && !released.place?.merge) {
        team.changeJob(released.id, { place: withMerge(released, now).place });
      }
    }
    for (const [job, entries] of sampleIntegrationHistory(now)) team.addHistory(job, entries);
    this.integrations.seed(sampleIntegrations(now));
    const app = teamIds.app;
    const lines = [...(this.activities.get(app) ?? []), ...sampleIntegrationActivity(now)]
      .sort((first, second) => Date.parse(first.at) - Date.parse(second.at))
      .map((entry, index) => ({ ...entry, seq: index + 1 }));
    this.activities.set(app, lines);
  }

  /**
   * Platforms and learning as the preview shows them (phase 3): 「檔案監看跨平台」 with its tasks
   * for Linux, Mac and both, its acceptance matrix (a cell failed, one old, the project's own
   * final check) and its debugging task; Gemini on the testing role with a record that makes it
   * able there; the members' records; and Work's team past its hours for the day. `withJobs`
   * adds the tasks too, which the live mock already has.
   */
  seedLearningSamples(withJobs = true): void {
    const now = this.runtime.now();
    teamsChecksOf(this.runtime).seedSamples();
    this.goals.add(sampleLearningGoal(now));
    const team = teamOf(this.runtime);
    if (withJobs) {
      const known = new Set(team.allJobs().map((job) => job.id));
      for (const job of [...sampleLearningJobs(now), sampleBudgetJob(now)].reverse()) {
        if (!known.has(job.id)) team.addJob(job);
      }
    }
    for (const [job, entries] of sampleLearningHistory(now)) team.addHistory(job, entries);
    if (!this.integrations.find(learningIds.goal, sampleLearningIntegration(now).repository)) {
      this.integrations.seed([sampleLearningIntegration(now)]);
    }
    this.learning.seedMatrix(sampleLearningMatrix(now));
    this.learning.seedRecords(sampleOutcomeRecords(now));
    // Gemini tests in the app team; Work's team allows 8 hours a day and 40 tasks a goal.
    this.teams = this.teams.map((one) => {
      if (one.id === teamIds.app) {
        return {
          ...one,
          roles: one.roles.map((role) =>
            role.id === 'testing' &&
            !role.members.some(
              (member) => 'agent' in member.worker && member.worker.agent === learningIds.gemini,
            )
              ? {
                  ...role,
                  members: [
                    ...role.members,
                    { ...agent(learningIds.gemini), concurrency: 2, running: 0 },
                  ],
                }
              : role,
          ),
        };
      }
      if (one.id === teamIds.work && one.dispatch) {
        return { ...one, dispatch: { ...one.dispatch, dailyRunHours: 8, goalMaxTasks: 40 } };
      }
      return one;
    });
    this.learning.countHoursUsed(teamIds.work, WORK_USED_TODAY);
    this.learning.remember();
    this.roles.replan();
    // A new day counts its hours from zero: the scheduler looks again at midnight.
    const midnight = new Date(now);
    midnight.setHours(24, 0, 0, 0);
    this.runtime.schedule(midnight.getTime() - now + 1000, () => this.roles.replan());
  }

  /** Platforms and learning's own mock, for tests that drive it. */
  learningMock(): MockLearning {
    return this.learning;
  }

  /** The integration branches' own mock, for tests that drive it. */
  integrationMock(): MockIntegrations {
    return this.integrations;
  }

  /** Dispatch's own mock, for tests that drive it. */
  dispatchMock(): MockDispatch {
    return this.dispatch;
  }

  /** Goal `goal`'s lead terminal is held by `/mcp`'s menu, the last message turned away. */
  holdLeadInMenu(goal: string, minutesAgo?: number): void {
    const session = this.goals.all().find((one) => one.id === goal)?.chat?.session;
    if (session) leadChatsOf(this.runtime).holdInMenu(session, minutesAgo);
  }

  /** Whether a menu or dialog holds goal `goal`'s lead terminal now. */
  isLeadTerminalHeld(goal: string): boolean {
    const session = this.goals.all().find((one) => one.id === goal)?.chat?.session;
    return session !== undefined && leadChatsOf(this.runtime).isTerminalHeld(session);
  }

  /** New goals' lead Claude Code stays starting while held, as behind a slow start or a prompt. */
  holdLeadStarts(isHeld: boolean): void {
    leadChatsOf(this.runtime).holdStarts(isHeld);
  }

  /** A task made as the daemon would make it, its event and all. */
  addJob(job: TeamJob): void {
    teamOf(this.runtime).addJob(job);
  }

  /** A task changed as the daemon would change it, its event and all. */
  changeJob(id: string, patch: Partial<TeamJob>): void {
    teamOf(this.runtime).changeJob(id, patch);
  }

  /** A line of the team's feed, as the daemon adds them. */
  addActivity(team: string, entry: Omit<TeamActivity, 'seq'>): TeamActivity {
    const list = this.activities.get(team) ?? [];
    const added: TeamActivity = { ...entry, seq: (list.at(-1)?.seq ?? 0) + 1 };
    this.activities.set(team, [...list, added].slice(-2000));
    this.runtime.emit({
      event: 'teams.activity',
      data: { team, entries: [structuredClone(added)] },
    });
    return added;
  }

  private jobs(): readonly TeamJob[] {
    return teamOf(this.runtime).allJobs();
  }

  private job(id: string): TeamJob {
    const found = teamOf(this.runtime).jobOf(id);
    return found ?? this.runtime.fail('not_found', `task ${id} was not found`, { reference: id });
  }

  /**
   * A model and effort new for `worker` in a role, as the daemon checks them: an account one of
   * the role editor's Claude Code models and efforts, an agent one of `team.agentOptions`.
   */
  private checkChoice(worker: TeamMemberRef, { model, effort }: Choice): void {
    if (!model && !effort) return;
    const refuse = (field: string, reason: string, message: string): never =>
      this.runtime.fail('invalid_request', message, { field, reason, worker: keyOf(worker) });
    if ('account' in worker) {
      if (model && !ROLE_MODELS.some((one) => one.value === model)) {
        refuse('model', 'unknown_model', `${model} is not a Claude Code model this account offers`);
      }
      if (effort && !(EFFORTS as readonly string[]).includes(effort)) {
        refuse('effort', 'unknown_effort', `${effort} is not a Claude Code effort`);
      }
      return;
    }
    const field = model ? 'model' : 'effort';
    const options =
      teamOf(this.runtime).agentOptionsOf(worker.agent) ??
      this.runtime.fail('not_found', `agent ${worker.agent} was not found`, {
        reference: worker.agent,
      });
    if (options.problem) {
      refuse(field, 'choices_unknown', `the models this agent offers cannot be read`);
    }
    if (options.models.length === 0) {
      refuse(field, 'no_choices', 'this agent takes no model or effort Claude Manager can set');
    }
    const chosen = model
      ? options.models.find((one) => one.id === model)
      : options.models.find((one) => one.isDefault);
    if (model && !chosen) refuse('model', 'unknown_model', `${model} is not one of its models`);
    const efforts = chosen ? chosen.efforts : options.models.flatMap((one) => one.efforts);
    if (effort && !efforts.includes(effort)) {
      refuse('effort', 'unknown_effort', `${effort} is not an effort that model takes`);
    }
  }

  private team(id: string): Team {
    const found = this.teams.find((team) => team.id === id);
    return (
      found ??
      this.runtime.fail('not_found', `team ${id} was not found`, { what: 'team', reference: id })
    );
  }

  private edit(id: string, change: (team: Team) => Team): Team {
    const next = { ...change(this.team(id)), updatedAt: this.runtime.timestamp() };
    this.teams = this.teams.map((team) => (team.id === id ? next : team));
    return this.changed(next);
  }

  private editRole(team: string, role: string, change: (role: TeamRole) => TeamRole): Team {
    return this.edit(team, (found) => {
      this.role(found, role);
      return {
        ...found,
        roles: found.roles.map((other) => (other.id === role ? change(other) : other)),
      };
    });
  }

  private changed(team: Team): Team {
    const counted = this.withRunning(team);
    this.runtime.emit({ event: 'teams.changed', data: structuredClone(counted) });
    return structuredClone(counted);
  }

  /** Each member's running tasks of its role (its main conversations for 監工), as now. */
  private withRunning(team: Team): Team {
    const jobs = this.jobs();
    return {
      ...team,
      roles: team.roles.map((role) => ({
        ...role,
        members: role.members.map((member) => ({
          ...member,
          running:
            role.id === 'lead'
              ? this.goals
                  .all()
                  .filter(
                    (goal) =>
                      goal.team === team.id &&
                      this.goals.isRunning(goal) &&
                      goal.lead !== undefined &&
                      keyOf(goal.lead.worker) === keyOf(member.worker),
                  ).length
              : jobs.filter(
                  (job) =>
                    job.place?.team === team.id &&
                    job.place.role === role.id &&
                    RUNNING_STATES.has(job.state) &&
                    (job.helper ? `account:${job.helper}` : `agent:${job.agent}`) ===
                      keyOf(member.worker),
                ).length,
        })),
      })),
    };
  }

  /** A task of a team changed: its team's places and the members' view follow. */
  private followJobs(): void {
    this.runtime.subscribe((event) => {
      if (event.event !== 'team.job' || !event.data.place?.team) return;
      const team = this.teams.find((one) => one.id === event.data.place?.team);
      if (!team) return;
      this.runtime.emit({ event: 'teams.changed', data: structuredClone(this.withRunning(team)) });
      this.runtime.emit({ event: 'teams.workers', data: structuredClone(this.workers()) });
    });
  }

  private workers(): TeamWorkerView[] {
    return sampleWorkers(
      this.teams,
      [...this.jobs()],
      { held: this.held, signedOut: this.signedOut() },
      this.runtime.now(),
      this.goals.all().filter((goal) => this.goals.isRunning(goal)),
    ).map((view) => ({ ...view, quota: this.dispatch.quotaOf(view) }));
  }

  /** The accounts whose Claude Code sign-in ended, by worker key. */
  private signedOut(): ReadonlySet<string> {
    return new Set(
      this.runtime.state.instances
        .filter((entry) => entry.status.signInEnded === true)
        .map((entry) => `account:${entry.instance.id}`),
    );
  }

  /** A sign-in ended or came back: goals and tasks move on or go on, and the members' view follows. */
  private followSignIns(): void {
    let known = [...this.signedOut()].sort().join();
    this.runtime.subscribe((event) => {
      if (event.event !== 'instance.status') return;
      const now = [...this.signedOut()].sort().join();
      if (now === known) return;
      known = now;
      this.goals.recheck();
      this.roles.replan();
      this.runtime.emit({ event: 'teams.workers', data: structuredClone(this.workers()) });
    });
  }

  /** Where a role goes before `before` (last without it); never before 監工. */
  private position(roles: readonly TeamRole[], before: string | undefined): number {
    if (before === undefined) return roles.length;
    if (before === 'lead') {
      this.runtime.fail('invalid_request', '監工 is always first', { reason: 'lead_role' });
    }
    const at = roles.findIndex((other) => other.id === before);
    return at >= 0
      ? at
      : this.runtime.fail('not_found', `role ${before} was not found`, {
          what: 'role',
          reference: before,
        });
  }

  private role(team: Team, id: string): TeamRole {
    const found = team.roles.find((role) => role.id === id);
    return (
      found ??
      this.runtime.fail('not_found', `role ${id} was not found`, { what: 'role', reference: id })
    );
  }
}

export { dispatchIds };

const kept = new WeakMap<MockRuntime, MockTeams>();
let latest: MockTeams | null = null;

export function teamsOf(runtime: MockRuntime): MockTeams {
  let teams = kept.get(runtime);
  if (!teams) {
    teams = new MockTeams(runtime);
    kept.set(runtime, teams);
    latest = teams;
  }
  return teams;
}

/** The teams of the mock made last, for tests that drive what the daemon would do. */
export function latestMockTeams(): MockTeams | null {
  return latest;
}
