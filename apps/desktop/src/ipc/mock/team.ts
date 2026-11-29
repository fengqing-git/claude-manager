import { isWorking } from '@/features/team/jobState';
import type { Methods } from '../methods';
import type {
  AgentOptions,
  HostAgent,
  InstanceId,
  TeamDeleted,
  TeamHistoryEntry,
  TeamJob,
  TeamJobState,
  TeamMemberName,
  TeamMemberRef,
  TeamNotificationKind,
  TeamSettings,
} from '../types';
import { HOME, ids } from './fixtures';
import type { MockRuntime } from './runtime';
import { MockTeamActivity } from './teamActivity';
import { MockAgents } from './teamAgents';
import { MockChecks } from './teamChecks';
import { deleteHandlers } from './teamDelete';
import { desktopSamples } from './teamDesktopSamples';
import { mapSamples, stressGoalsFromUrl, stressSamples } from './teamMapSamples';
import { sampleNotices } from './teamNoticeSamples';
import { MockNotices } from './teamNotices';
import { MockOrders } from './teamOrders';
import { orderTool, type ToolAnswer } from './teamOrderTools';
import { quotaOf } from './teamQuota';
import { numbered, sampleHistory, sampleJobs, sampleReport } from './teamSamples';
import { sampleDispatchJobs, withPlacement } from './teams/dispatchSamples';
import { sampleIntegrationJobs, withMerge } from './teams/integrationSamples';
import { sampleBudgetJob, sampleLearningJobs } from './teams/learningSamples';
import type { MemberRefusal } from './teams/roleWork';
import { sampleRoleJobs } from './teams/samples';
import { loginRun } from './transcripts/loginRun';

type TeamMethod =
  | 'team.agents'
  | 'team.detectAgents'
  | 'team.agentCatalog'
  | 'team.addAgent'
  | 'team.updateAgent'
  | 'team.removeAgent'
  | 'team.checkAgent'
  | 'team.agentOptions'
  | 'team.get'
  | 'team.set'
  | 'team.jobs'
  | 'team.pause'
  | 'team.resume'
  | 'team.cancel'
  | 'team.reply'
  | 'team.report'
  | 'team.clean'
  | 'team.transcript'
  | 'team.addImage'
  | 'team.steer'
  | 'team.adopt'
  | 'team.notifications'
  | 'team.notified'
  | 'team.create'
  | 'team.update'
  | 'team.move'
  | 'team.accept'
  | 'team.sendBack'
  | 'team.reassign'
  | 'team.answer'
  | 'team.projects'
  | 'team.setProject'
  | 'team.reviewPolicy'
  | 'team.setReviewPolicy'
  | 'team.setRisk'
  | 'team.history'
  | 'team.setFactory'
  | 'team.watching'
  | 'team.acceptances';
type Handlers = {
  [M in TeamMethod]: (
    params: Methods[M]['params'],
  ) => Methods[M]['result'] | Promise<Methods[M]['result']>;
};

/** What the chat bridge's scripted leader asks of `mcp__team__*`. */
export interface MockTeamTools {
  helpers(): string;
  delegate(input: Record<string, unknown>): { isError: boolean; text: string };
  job(id: string): TeamJob | undefined;
  /** `wait` told the leader how the task stands: its state need not be told again. */
  learned(id: string): void;
  /** A work-order tool (`create_tasks`, `accept`…), answered as the daemon answers it. */
  order(tool: string, input: Record<string, unknown>, folder: string): ToolAnswer;
  /** Moves a task on by itself, as its worker would: to review, a failure, a question. */
  settle(id: string, patch: Partial<TeamJob>): void;
  /** The person switches the factory, as on the 協作 page. */
  setFactory(running: boolean): void;
}

/** What the role-based teams' mock (`teams/`) says of the members of a team's roles. */
export interface MockRoleMembers {
  /** Why `to` may not take `job` of its role now, in the daemon's words; null when it may. */
  refusal(job: TeamJob, to: TeamMemberRef): MemberRefusal | null;
  /** The 監工 that handed a team's task out, as its history's `created` names it. */
  leadOf(job: TeamJob): TeamMemberName | undefined;
}

const FINISHED: readonly TeamJobState[] = ['done', 'failed', 'cancelled'];
/** What a task's conversation hears when its run stops in each state. */
const ENDINGS: Partial<Record<TeamJobState, TeamNotificationKind>> = {
  done: 'finished',
  failed: 'failed',
  paused: 'paused',
  cancelled: 'cancelled',
};
function jobId(taken: (id: string) => boolean): string {
  const letters = 'abcdefghijklmnopqrstuvwxyz0123456789';
  for (;;) {
    let id = 't';
    for (let index = 0; index < 4; index += 1) {
      id += letters[Math.floor(Math.random() * letters.length)];
    }
    if (!taken(id)) return id;
  }
}

/**
 * Tasks handed between accounts, as the daemon keeps them: Work hands tasks to Personal and
 * Research. Jobs move on by themselves while the mock is live, and on request in tests.
 */
export class MockTeam {
  private readonly settings = new Map<InstanceId, TeamSettings>();
  private jobs: TeamJob[] = [];
  private readonly agents: MockAgents;
  private readonly activity: MockTeamActivity;
  private readonly notices: MockNotices;
  private readonly orders: MockOrders;
  private readonly checks: MockChecks;
  private roleMembers: MockRoleMembers | null = null;

  constructor(private readonly runtime: MockRuntime) {
    const now = runtime.now();
    const lookup = (id: string) => this.jobs.find((job) => job.id === id);
    this.agents = new MockAgents(runtime);
    this.notices = new MockNotices({
      runtime,
      lookup,
      update: (job, patch) => this.update(job, patch),
    });
    this.activity = new MockTeamActivity({
      runtime,
      agents: this.agents,
      find: (id) => this.find(id),
      lookup,
      update: (job, patch) => this.update(job, patch),
      notify: (job, kind, text) => this.notices.add(job, kind, text),
    });
    this.checks = new MockChecks({
      runtime,
      find: (id) => this.find(id),
      update: (job, patch) => this.update(job, patch),
    });
    this.orders = new MockOrders({
      runtime,
      jobs: () => this.jobs,
      add: (job) => {
        this.jobs = [job, ...this.jobs];
        this.runtime.emit({ event: 'team.job', data: structuredClone(job) });
      },
      find: (id) => this.find(id),
      update: (job, patch) => this.update(job, patch),
      settingsOf: (instance) => this.settingsOf(instance),
      saveSettings: (settings) => {
        this.settings.set(settings.instance, structuredClone(settings));
        this.runtime.emit({ event: 'team.changed', data: structuredClone(settings) });
      },
      begin: (job, message) => {
        if (message) this.activity.handedOver(job, message);
        this.activity.begin(job);
      },
      quotaRest: (helper) => quotaOf(runtime).resting(helper),
      memberRefusal: (job, to) => this.roleMembers?.refusal(job, to) ?? null,
      createdLead: (job) => this.roleMembers?.leadOf(job),
    });
    this.settings.set(ids.work, {
      instance: ids.work,
      enabled: true,
      helpers: [ids.personal, ids.research],
      agents: ['a1cx', 'a2cl'],
      factoryRunning: true,
    });
    this.settings.set(ids.clientA, {
      instance: ids.clientA,
      enabled: true,
      helpers: [ids.work, ids.research],
      agents: ['a1cx', 'a3ai'],
      factoryRunning: true,
    });
    // The browser preview gets a long history, the work orders, the tasks from Work's 桌面版 and
    // Work's bigger projects for the map to look at; tests keep the short list.
    const desktop = runtime.options.live ? desktopSamples(now) : null;
    this.jobs = desktop
      ? numbered([
          ...sampleJobs(now),
          ...sampleHistory(now),
          ...this.orders.seed(now),
          ...desktop.jobs,
          ...mapSamples(now),
          ...stressSamples(now, stressGoalsFromUrl()),
          ...sampleRoleJobs(now).map((job) => withMerge(withPlacement(job, now), now)),
          ...sampleDispatchJobs(now),
          ...sampleIntegrationJobs(now),
          ...sampleLearningJobs(now),
          sampleBudgetJob(now),
        ])
      : sampleJobs(now);
    this.notices.seed(sampleNotices(now));
    if (desktop) {
      this.notices.seed(desktop.notices);
      this.orders.hold(desktop.acceptance);
    }
    // The scripted tasks go on from where their scripts are, a step every second or three,
    // so the live transcripts and the cards have something to follow.
    if (runtime.options.live) {
      this.activity.playAll(this.jobs);
      // Client A's task gets going a moment later and finishes, so its ending can be seen.
      runtime.schedule(5000, () => {
        const job = this.jobs.find((candidate) => candidate.id === 'tn2w5');
        if (job?.state !== 'starting') return;
        this.update(job, {
          state: 'working',
          model: 'claude-sonnet-5-5',
          effort: 'high',
          session: `${job.id}-session`,
        });
        this.activity.begin(job);
      });
    }
  }

  handlers(): Handlers {
    return {
      'team.get': ({ instance }) =>
        this.settingsOf(this.runtime.findInstance(instance).instance.id),
      'team.set': ({ instance, enabled, helpers, agents }) => {
        const leader = this.runtime.findInstance(instance).instance.id;
        // As the daemon: turning an account's own 協作 on again would hand out new work the old way.
        if (enabled && !this.runtime.options.oldCollaboration && !this.settingsOf(leader).enabled) {
          this.runtime.fail(
            'invalid_request',
            'tasks are now handed out in teams, on the Collaboration page',
            { reason: 'handed_out_in_team' },
          );
        }
        const known = new Set(this.runtime.state.instances.map((entry) => entry.instance.id));
        if (helpers.some((helper) => helper === leader || !known.has(helper))) {
          this.runtime.fail('invalid_request', 'helpers must be other existing accounts');
        }
        if (agents.some((agent) => !this.agents.has(agent))) {
          this.runtime.fail('invalid_request', 'agents must be registered on this computer');
        }
        const next: TeamSettings = {
          instance: leader,
          enabled,
          helpers: [...new Set(helpers)],
          agents: [...new Set(agents)],
          factoryRunning: this.settingsOf(leader).factoryRunning,
        };
        this.settings.set(leader, next);
        this.runtime.emit({ event: 'team.changed', data: structuredClone(next) });
        return structuredClone(next);
      },
      'team.jobs': () => structuredClone(this.jobs),
      'team.pause': ({ job }) => this.pause(this.find(job)),
      'team.resume': ({ job }) => this.resume(this.find(job)),
      'team.cancel': ({ job }) => this.cancel(this.find(job)),
      'team.reply': ({ job, message }) => this.reply(this.find(job), message),
      'team.report': ({ job }) => sampleReport(this.find(job)),
      'team.clean': ({ job, deleteBranch, force }) =>
        this.clean(this.find(job), deleteBranch, force),
      ...this.activity.handlers(),
      ...this.notices.handlers(),
      ...this.orders.handlers(),
      ...this.checks.handlers(),
      ...this.deleting(),
      // As the daemon: an agent can't go while one of its tasks runs.
      ...this.agents.handlers((agent) =>
        this.jobs.some((job) => job.agent === agent && isWorking(job.state)),
      ),
    };
  }

  /** The tools as one leader's Claude Code sees them. */
  toolsFor(leader: InstanceId): MockTeamTools {
    return {
      helpers: () => this.helpersText(leader),
      delegate: (input) => this.delegate(leader, input),
      job: (id) => {
        const job = this.jobs.find((candidate) => candidate.id === id);
        return job && structuredClone(job);
      },
      learned: (id) => this.notices.learned(id),
      order: (tool, input, folder) => {
        const handlers = this.handlers();
        return orderTool(
          {
            leader,
            folder,
            call: (method, params) =>
              (handlers[method] as (value: typeof params) => unknown)(params) as never,
            jobs: () => this.jobs,
            settings: () => this.settingsOf(leader),
          },
          tool,
          input,
        );
      },
      settle: (id, patch) => {
        const job = this.jobs.find((candidate) => candidate.id === id);
        if (job) this.update(job, patch);
      },
      setFactory: (running) => {
        void this.handlers()['team.setFactory']({ instance: leader, running });
      },
    };
  }

  private settingsOf(instance: InstanceId): TeamSettings {
    const known = new Set(this.runtime.state.instances.map((entry) => entry.instance.id));
    const saved = this.settings.get(instance) ?? {
      instance,
      enabled: false,
      helpers: [],
      agents: [],
      factoryRunning: true,
    };
    return {
      ...saved,
      helpers: saved.helpers.filter((helper) => known.has(helper)),
      agents: saved.agents.filter((agent) => this.agents.has(agent)),
    };
  }

  /** Every task, for the role-based teams' mock (`teams/`). */
  allJobs(): readonly TeamJob[] {
    return this.jobs;
  }

  /** A task the role-based teams' mock made (`teams.createTasks`). */
  addJob(job: TeamJob): void {
    this.jobs = [job, ...this.jobs];
    this.runtime.emit({ event: 'team.job', data: structuredClone(job) });
  }

  /** A task changed as the daemon changes one, for the role-based teams' mock and its tests. */
  changeJob(id: string, patch: Partial<TeamJob>): TeamJob {
    return this.update(this.find(id), patch);
  }

  /** History entries of a seeded task, as the daemon would have kept them. */
  addHistory(id: string, entries: readonly TeamHistoryEntry[]): void {
    this.orders.addHistory(id, entries);
  }

  /** A task as it is now, if there is one. */
  jobOf(id: string): TeamJob | undefined {
    return this.jobs.find((candidate) => candidate.id === id);
  }

  /** Deletes tasks as `team.delete` does, for a team the role-based teams' mock deletes. */
  deleteJobs(jobs: string[], cancel: boolean): Promise<TeamDeleted> {
    return this.deleting()['team.delete']({ jobs, cancel, clean: false, force: false });
  }

  private deleting() {
    return deleteHandlers({
      runtime: this.runtime,
      lookup: (id) => this.jobs.find((job) => job.id === id),
      cancel: (job) => this.cancel(job),
      remove: (id) => {
        this.jobs = this.jobs.filter((job) => job.id !== id);
        this.notices.forget(id);
      },
    });
  }

  /** The role-based teams' mock answers for the members of its roles from now on. */
  /** The agents on this computer as `team.agents` lists them, for dispatch's profiles. */
  hostAgents(): HostAgent[] {
    return this.agents.handlers(() => false)['team.agents'](null);
  }

  /** The models a registered agent offers, as `team.agentOptions` reads them. */
  agentOptionsOf(id: string): AgentOptions | undefined {
    return this.agents.optionsOf(id);
  }

  useRoleMembers(members: MockRoleMembers): void {
    this.roleMembers = members;
  }

  private find(id: string): TeamJob {
    const job = this.jobs.find((candidate) => candidate.id === id);
    return job ?? this.runtime.fail('not_found', `task ${id} was not found`, { reference: id });
  }

  private update(job: TeamJob, patch: Partial<TeamJob>): TeamJob {
    const now = this.runtime.timestamp();
    const wasRunning = isWorking(job.state);
    const isRunning = patch.state === undefined ? wasRunning : isWorking(patch.state);
    // A run is timed from its start to the moment it stops; cleaning up is not part of it.
    if (isRunning && !wasRunning) Object.assign(job, { runStartedAt: now, runEndedAt: undefined });
    if (!isRunning && wasRunning) Object.assign(job, { runEndedAt: now });
    const before = job.state;
    Object.assign(job, patch, { updatedAt: now });
    this.runtime.emit({ event: 'team.job', data: structuredClone(job) });
    if (job.state !== before) this.noticeEnd(job);
    return structuredClone(job);
  }

  /** A run that stopped tells its conversation, unless messages waiting for it go on at once. */
  private noticeEnd(job: TeamJob): void {
    const kind = ENDINGS[job.state];
    if (!kind || this.activity.runs.hasHeld(job.id)) return;
    const text = (job.state === 'done' ? (job.summary ?? job.note) : job.note) ?? '';
    this.notices.add(job, kind, text);
  }

  private refuse(job: TeamJob, action: string): never {
    return this.runtime.fail('invalid_request', `cannot ${action} a task that is ${job.state}`);
  }

  private pause(job: TeamJob): TeamJob {
    if (job.state !== 'starting' && job.state !== 'working') this.refuse(job, 'pause');
    return this.activity.stopAtStep(job, (paused) =>
      paused.step
        ? `暫停時「${paused.step}」還沒做完；它在這台電腦上開的背景工作也已停止，繼續時會重新執行這一步。`
        : undefined,
    );
  }

  private resume(job: TeamJob): TeamJob {
    if (job.state !== 'paused') this.refuse(job, 'resume');
    return this.activity.resume(job);
  }

  private cancel(job: TeamJob): TeamJob {
    if (FINISHED.includes(job.state)) this.refuse(job, 'cancel');
    this.activity.close(job, '任務已取消，這則訊息沒有送到。');
    return this.update(job, { state: 'cancelled' });
  }

  private reply(job: TeamJob, message: string): TeamJob {
    if (!message.trim()) this.runtime.fail('invalid_request', 'message is empty');
    if (!['done', 'paused', 'failed'].includes(job.state)) this.refuse(job, 'reply to');
    if (!job.session) this.runtime.fail('invalid_request', 'the helper never started');
    return this.activity.reply(job, message);
  }

  /** Branches count as merged only once deleted; changes left in the worktree need force. */
  private clean(job: TeamJob, deleteBranch: boolean, force: boolean): TeamJob {
    if (!FINISHED.includes(job.state) && job.state !== 'paused') this.refuse(job, 'clean');
    if (!force && sampleReport(job).uncommitted.length > 0) {
      this.runtime.fail('invalid_request', 'the worktree has uncommitted changes');
    }
    if (deleteBranch && !force) {
      this.runtime.fail('invalid_request', `${job.branch} is not merged into the current branch`);
    }
    this.activity.close(job, 'worktree 已清理，這則訊息沒有送到。');
    return this.update(job, { cleaned: true });
  }

  private helpersText(leader: InstanceId): string {
    const setting = this.settingsOf(leader);
    const helpers = setting.enabled
      ? this.runtime.state.instances.filter((entry) => setting.helpers.includes(entry.instance.id))
      : [];
    return JSON.stringify({
      helpers: helpers.map((entry) => ({
        account: entry.instance.name,
        command: `claude${entry.instance.slot}`,
        state: entry.status.state.kind,
        folderShared: true,
        writable: true,
        activeJobs: this.jobs.filter(
          (job) => job.helper === entry.instance.id && !FINISHED.includes(job.state),
        ).length,
      })),
    });
  }

  private delegate(
    leader: InstanceId,
    input: Record<string, unknown>,
  ): { isError: boolean; text: string } {
    const word = (key: string) => (typeof input[key] === 'string' ? (input[key] as string) : '');
    const setting = this.settingsOf(leader);
    const entry = this.runtime.state.instances.find(
      (candidate) =>
        candidate.instance.name.toLowerCase() === word('account').toLowerCase() ||
        `claude${candidate.instance.slot}` === word('account'),
    );
    if (!entry || !setting.enabled || !setting.helpers.includes(entry.instance.id)) {
      const error = `${word('account')} is not an account this one may hand tasks to`;
      return { isError: true, text: JSON.stringify({ error }) };
    }
    const id = jobId((candidate) => this.jobs.some((job) => job.id === candidate));
    const account = entry.instance.name.toLowerCase().replace(/[^a-z0-9]+/g, '-');
    const now = this.runtime.timestamp();
    const job: TeamJob = {
      id,
      leader,
      number:
        1 +
        Math.max(
          0,
          ...this.jobs.filter((other) => other.leader === leader).map((other) => other.number),
        ),
      priority: 'normal',
      rank: Date.parse(this.runtime.timestamp()) * 1024,
      eligibility: { accounts: [entry.instance.id] },
      folder: `${HOME}/Developer/app`,
      helper: entry.instance.id,
      helperName: entry.instance.name,
      title: word('title') || word('task').slice(0, 60),
      state: 'starting',
      branch: `cm/${account}/${id}`,
      worktree: `${HOME}/Developer/app/.claude/worktrees/cm-${account}-${id}`,
      createdAt: now,
      updatedAt: now,
    };
    this.jobs = [job, ...this.jobs];
    this.runtime.emit({ event: 'team.job', data: structuredClone(job) });
    this.activity.handedOver(job, word('task') || job.title);
    this.runtime.schedule(1500, () => {
      if (job.state !== 'starting') return;
      this.update(job, {
        state: 'working',
        model: word('model') || 'claude-sonnet-5-5',
        effort: word('effort') || 'high',
      });
      // The scripted leader hands over sign-in work: the helper plays the full sign-in run.
      this.activity.begin(job, loginRun(job));
    });
    return {
      isError: false,
      text: JSON.stringify({
        job: id,
        helper: entry.instance.name,
        branch: job.branch,
        worktree: job.worktree,
        base: 'main',
        state: job.state,
        note: 'Uncommitted changes in your folder were not carried over.',
      }),
    };
  }
}

const teams = new WeakMap<MockRuntime, MockTeam>();

/** The one team of a mock daemon, for its handlers and its chat sessions alike. */
export function teamOf(runtime: MockRuntime): MockTeam {
  let team = teams.get(runtime);
  if (!team) {
    team = new MockTeam(runtime);
    teams.set(runtime, team);
  }
  return team;
}
