// Work orders in the mock daemon: tasks queue per main account with a number, priority,
// eligibility and dependencies; a small scheduler starts them while the factory runs, and the
// main account accepts or sends back what comes back. Every round is kept as history.
import type { Methods } from '../methods';
import type {
  InstanceId,
  TeamAcceptance,
  TeamAccountQuota,
  TeamEligibility,
  TeamHistoryEntry,
  TeamJob,
  TeamJobState,
  TeamMemberName,
  TeamMemberRef,
  TeamNewTask,
  TeamPriority,
  TeamSettings,
  TeamWaiting,
} from '../types';
import { HOME, ids } from './fixtures';
import type { MockRuntime } from './runtime';
import { orderSamples } from './teamOrderSamples';
import type { MemberRefusal } from './teams/roleWork';
import { account, agent, teamIds } from './teams/samples';

type OrderMethod =
  | 'team.create'
  | 'team.update'
  | 'team.move'
  | 'team.accept'
  | 'team.sendBack'
  | 'team.retry'
  | 'team.reassign'
  | 'team.answer'
  | 'team.history'
  | 'team.setFactory'
  | 'team.watching'
  | 'team.acceptances';
type Handlers = {
  [M in OrderMethod]: (
    params: Methods[M]['params'],
  ) => Methods[M]['result'] | Promise<Methods[M]['result']>;
};

/** What work orders need of the mock's task list. */
export interface OrdersHost {
  runtime: MockRuntime;
  jobs(): TeamJob[];
  add(job: TeamJob): void;
  find(id: string): TeamJob;
  update(job: TeamJob, patch: Partial<TeamJob>): TeamJob;
  settingsOf(instance: InstanceId): TeamSettings;
  saveSettings(settings: TeamSettings): void;
  /** The worker starts on the task (`team.create`d or sent back). */
  begin(job: TeamJob, message?: string): void;
  /** The account's usage while it takes no new tasks for it (nearly full or limited). */
  quotaRest(helper: string): TeamAccountQuota | undefined;
  /** Why `to` may not take `job` of its role now (`team.reassign {to}`); null when it may. */
  memberRefusal(job: TeamJob, to: TeamMemberRef): MemberRefusal | null;
  /** The 監工 that handed a team's task out (`TeamCreated.lead`). */
  createdLead(job: TeamJob): TeamMemberName | undefined;
}

const PRIORITIES: readonly TeamPriority[] = ['urgent', 'high', 'normal', 'low'];
/** What a task tried again (`team.retry`) is told; the daemon adds why the last run stopped. */
const RETRY_NOTE = '[Trying again after the last run stopped]\n\nContinue from where you left off.';
const WAITING: readonly TeamJobState[] = ['queued', 'changes_requested'];
const RUNNING: readonly TeamJobState[] = ['starting', 'working', 'pausing'];
const START_MS = 1500;
/** The mock lets each main account run this many tasks at once. */
const RUNNING_PER_LEADER = 3;
const MINUTE = 60_000;
/** Why `team.create` is refused once tasks are handed out in teams (`lead_legacy.rs`). */
const HANDED_OUT_IN_TEAMS =
  "tasks are now handed out in teams: a team's lead (監工) gives them to its roles in the Collaboration page of Claude Manager; these tools only finish this account's old tasks (accept, answer, send back)";

function newId(taken: (id: string) => boolean): string {
  const letters = 'abcdefghijklmnopqrstuvwxyz0123456789';
  for (;;) {
    let id = 't';
    for (let index = 0; index < 4; index += 1) {
      id += letters[Math.floor(Math.random() * letters.length)];
    }
    if (!taken(id)) return id;
  }
}

function slug(name: string): string {
  return name.toLowerCase().replace(/[^a-z0-9]+/g, '-') || 'helper';
}

function keyOf(worker: TeamMemberRef): string {
  return 'account' in worker ? `account:${worker.account}` : `agent:${worker.agent}`;
}

function isAnyone(eligibility: TeamEligibility | undefined): boolean {
  return (
    !eligibility ||
    ((eligibility.accounts ?? []).length === 0 &&
      (eligibility.agents ?? []).length === 0 &&
      (eligibility.kinds ?? []).length === 0)
  );
}

export class MockOrders {
  private readonly history = new Map<string, TeamHistoryEntry[]>();
  private readonly specs = new Map<string, { task: string; criteria?: string }>();
  private readonly acceptances = new Map<string, TeamAcceptance>();
  /** Tasks tried again that have not started yet. */
  private readonly retried = new Set<string>();
  /** Tasks handed to someone else, by the account they left: the next worker is another one. */
  private readonly leftBy = new Map<string, string>();

  constructor(private readonly host: OrdersHost) {
    if (host.runtime.options.live) host.runtime.schedule(3000, () => this.tick());
  }

  handlers(): Handlers {
    return {
      'team.create': ({ instance, folder, tasks }) => {
        const leader = this.host.runtime.findInstance(instance).instance.id;
        if (!this.host.runtime.options.oldCollaboration) {
          this.host.runtime.fail('invalid_request', HANDED_OUT_IN_TEAMS, {
            reason: 'handed_out_in_team',
          });
        }
        if (tasks.length === 0 || tasks.length > 100) {
          this.host.runtime.fail('invalid_request', 'give 1 to 100 tasks');
        }
        const created: TeamJob[] = [];
        for (const [index, task] of tasks.entries()) {
          created.push(this.create(leader, folder, task, index, created));
        }
        this.pump();
        return structuredClone(created);
      },
      'team.update': ({ job, title, task, criteria, priority, eligibility, dependsOn, folder }) => {
        const found = this.host.find(job);
        const neverStarted = found.state === 'queued' && !found.runStartedAt;
        // No worktree yet: it may move, and go to anyone eligible.
        const unplaced =
          !found.worktree &&
          ['queued', 'changes_requested', 'failed', 'paused'].includes(found.state);
        if (task !== undefined && !neverStarted) {
          this.host.runtime.fail('invalid_request', 'the task started already');
        }
        if ((eligibility !== undefined || folder !== undefined) && !neverStarted && !unplaced) {
          this.host.runtime.fail(
            'invalid_request',
            found.worktree
              ? 'the task already has a worktree in its folder, and moving it would lose that work'
              : 'only a task that waits, failed or paused can change its folder or eligibility',
          );
        }
        if (folder !== undefined && !folder.startsWith('/')) {
          this.host.runtime.fail(
            'invalid_request',
            'folder is not a folder shared with the account',
          );
        }
        if (task !== undefined || criteria !== undefined) {
          const spec = this.specs.get(job) ?? { task: '' };
          this.specs.set(job, {
            task: task ?? spec.task,
            criteria: criteria === '' ? undefined : (criteria ?? spec.criteria),
          });
        }
        const moves = folder !== undefined || (eligibility !== undefined && !neverStarted);
        const updated = this.host.update(found, {
          ...(title !== undefined ? { title } : {}),
          ...(priority !== undefined ? { priority } : {}),
          ...(eligibility !== undefined ? { eligibility } : {}),
          ...(dependsOn !== undefined ? { dependsOn } : {}),
          ...(folder !== undefined ? { folder } : {}),
          ...(moves
            ? { helper: undefined, agent: undefined, helperName: '', branch: '', worktree: '' }
            : {}),
        });
        // The queue looks again at once: a removed prerequisite no longer holds it.
        this.pump();
        return this.host.find(updated.id);
      },
      'team.move': ({ job, priority, before }) => {
        const found = this.host.find(job);
        if (!WAITING.includes(found.state)) {
          this.host.runtime.fail('invalid_request', 'only a waiting task can be moved');
        }
        const target = before ? this.host.find(before) : undefined;
        const into = priority ?? target?.priority ?? found.priority;
        const queue = this.queueOf(found.leader, into).filter((other) => other.id !== job);
        const next = target ? queue.indexOf(target) : -1;
        const rank =
          next < 0
            ? (queue.at(-1)?.rank ?? Date.now() * 1024) + 1024
            : next === 0
              ? (queue[0]?.rank ?? 0) - 1024
              : ((queue[next - 1]?.rank ?? 0) + (queue[next]?.rank ?? 0)) / 2;
        return this.host.update(found, { priority: into, rank: Math.floor(rank) });
      },
      'team.accept': ({ job, note }) => {
        const found = this.host.find(job);
        if (!['review', 'paused', 'failed', 'changes_requested'].includes(found.state)) {
          this.host.runtime.fail('invalid_request', `cannot accept a task that is ${found.state}`);
        }
        this.review(found, 'accepted', note ?? '');
        const accepted = this.host.update(found, { state: 'done', waiting: undefined });
        this.pump();
        return accepted;
      },
      'team.sendBack': ({ job, feedback }) => {
        const found = this.host.find(job);
        if (!feedback.trim()) this.host.runtime.fail('invalid_request', 'feedback is empty');
        if (!['review', 'done', 'paused', 'failed'].includes(found.state)) {
          this.host.runtime.fail(
            'invalid_request',
            `cannot send back a task that is ${found.state}`,
          );
        }
        this.review(found, 'sent_back', feedback);
        const head = this.queueOf(found.leader, found.priority)[0];
        const sent = this.host.update(found, {
          state: 'changes_requested',
          round: (found.round ?? 0) + 1,
          rank: (head?.rank ?? found.rank) - 1024,
          reviewing: undefined,
        });
        this.pump();
        return sent;
      },
      'team.retry': ({ job }) => {
        const found = this.host.find(job);
        if (!['failed', 'paused'].includes(found.state)) {
          this.host.runtime.fail(
            'invalid_request',
            `cannot try again a task that is ${found.state}`,
          );
        }
        if (found.cleaned) {
          this.host.runtime.fail('invalid_request', "the task's worktree was removed");
        }
        this.retried.add(found.id);
        this.append(found.id, { kind: 'retry', by: 'user', at: this.host.runtime.timestamp() });
        const head = this.queueOf(found.leader, found.priority)[0];
        const queued = this.host.update(found, {
          state: 'queued',
          rank: (head?.rank ?? found.rank) - 1024,
          note: undefined,
          noteKind: undefined,
          waiting: undefined,
          step: undefined,
          summary: undefined,
        });
        this.pump();
        return queued;
      },
      'team.reassign': ({ job, eligibility, to }) => {
        const found = this.host.find(job);
        // In the daemon's order (`reassign_to`), each with its `reason`.
        const refuse = (reason: string, message: string): never =>
          this.host.runtime.fail('invalid_request', message, { job, reason });
        if (RUNNING.includes(found.state)) {
          refuse('task_running', 'the task is running; pause or cancel it first');
        }
        if (!WAITING.includes(found.state) && !['paused', 'failed'].includes(found.state)) {
          refuse(
            'task_not_movable',
            'only a task that waits, paused or failed can go to someone else',
          );
        }
        if (eligibility && to) refuse('eligibility_and_to', 'give eligibility or to, not both');
        if (to) {
          if (!found.place?.role) {
            refuse('not_a_team_task', 'only a task of a team goes to a named member');
          }
          const problem = this.host.memberRefusal(found, to);
          if (problem) refuse(problem.reason, problem.message);
        }
        const left: TeamMemberRef | undefined = found.helper
          ? { account: found.helper }
          : found.agent
            ? { agent: found.agent }
            : undefined;
        if (to && left && keyOf(left) === keyOf(to)) {
          // Back to the member it had: it goes on with it, in its own conversation.
          const kept = WAITING.includes(found.state)
            ? found
            : this.host.update(found, { state: 'queued' });
          this.pump();
          return structuredClone(kept);
        }
        // In a team, the member named takes it now, in the same worktree and branch.
        const taker = to
          ? 'account' in to
            ? { helper: to.account, helperName: account(to.account).name }
            : { agent: to.agent, helperName: agent(to.agent).name }
          : {};
        if (!left) {
          // Never given anyone: only who takes it changes, and no history says it moved.
          if (!to) {
            this.host.runtime.fail('invalid_request', 'the task has not been given to anyone yet', {
              job,
            });
          }
          const taken = this.host.update(found, { ...taker, waiting: undefined });
          this.pump();
          return taken;
        }
        // The next worker goes on in the same worktree and branch, resuming the conversation.
        this.append(found.id, {
          kind: 'reassigned',
          by: 'user',
          from: { helper: found.helper, agent: found.agent, name: found.helperName },
          contextLost: false,
          at: this.host.runtime.timestamp(),
        });
        if (found.helper) this.leftBy.set(found.id, found.helper);
        const head = this.queueOf(found.leader, found.priority)[0];
        const freed = this.host.update(found, {
          helper: undefined,
          agent: undefined,
          helperName: '',
          ...(WAITING.includes(found.state)
            ? {}
            : { state: 'queued' as const, rank: (head?.rank ?? found.rank) - 1024 }),
          note: undefined,
          noteKind: undefined,
          waiting: undefined,
          step: undefined,
          ...(eligibility ? { eligibility } : {}),
          ...taker,
        });
        this.pump();
        return freed;
      },
      'team.answer': ({ job, question, answer }) => {
        const found = this.host.find(job);
        if (found.state !== 'waiting_answer' || found.question?.id !== question) {
          this.host.runtime.fail('invalid_request', 'the task has no such open question');
        }
        if (!answer.trim()) this.host.runtime.fail('invalid_request', 'answer is empty');
        this.append(found.id, {
          kind: 'answer',
          question,
          by: 'user',
          text: answer,
          at: this.host.runtime.timestamp(),
        });
        const head = this.queueOf(found.leader, found.priority)[0];
        const answered = this.host.update(found, {
          state: 'queued',
          question: undefined,
          rank: (head?.rank ?? found.rank) - 1024,
        });
        this.pump();
        return answered;
      },
      'team.history': ({ job }) => {
        const found = this.host.find(job);
        const spec = this.specs.get(job);
        return {
          job,
          number: found.number,
          task: spec?.task ?? found.title,
          ...(spec?.criteria ? { criteria: spec.criteria } : {}),
          entries: structuredClone(this.withCreated(found)),
        };
      },
      'team.setFactory': ({ instance, running }) => {
        const leader = this.host.runtime.findInstance(instance).instance.id;
        const settings = { ...this.host.settingsOf(leader), factoryRunning: running };
        this.host.saveSettings(settings);
        this.pump();
        return structuredClone(settings);
      },
      'team.watching': () => null,
      'team.acceptances': () => structuredClone([...this.acceptances.values()]),
    };
  }

  /** What happened to a seeded task, as its history would keep it (phase 2's samples). */
  addHistory(id: string, entries: readonly TeamHistoryEntry[]): void {
    this.history.set(id, [...(this.history.get(id) ?? []), ...structuredClone(entries)]);
  }

  /** A background acceptance that already holds when the preview opens. */
  hold(run: TeamAcceptance): void {
    this.acceptances.set(run.conversation, structuredClone(run));
  }

  /** Sample orders for the browser preview: one in every new state. */
  seed(now: number): TeamJob[] {
    const at = (minutesAgo: number) => new Date(now - minutesAgo * MINUTE).toISOString();
    const order = (
      id: string,
      patch: Partial<TeamJob> & Pick<TeamJob, 'title' | 'state' | 'priority'>,
      minutesAgo: number,
    ): TeamJob => ({
      id,
      leader: ids.work,
      number: 0,
      rank: Date.parse(at(minutesAgo)) * 1024,
      folder: `${HOME}/Developer/app`,
      helperName: '',
      branch: '',
      worktree: '',
      createdAt: at(minutesAgo),
      updatedAt: at(minutesAgo),
      ...patch,
    });
    const jobs = [
      order(
        'to1u9',
        {
          title: '修正結帳頁在 Safari 的崩潰',
          state: 'queued',
          priority: 'urgent',
          waiting: { reason: 'workers_busy' },
        },
        1,
      ),
      order(
        'to2h4',
        {
          title: '把設定頁拆成分頁',
          state: 'queued',
          priority: 'high',
          eligibility: { kinds: ['account', 'codex'] },
          waiting: { reason: 'workers_busy' },
        },
        8,
      ),
      order(
        'to3n7',
        {
          title: '補上設定頁的單元測試',
          state: 'queued',
          priority: 'normal',
          dependsOn: ['to2h4'],
          waiting: { reason: 'dependencies', jobs: ['to2h4'] },
        },
        7,
      ),
      order(
        'to4l2',
        {
          title: '整理 README 的安裝步驟',
          state: 'queued',
          priority: 'low',
          waiting: { reason: 'workers_busy' },
        },
        30,
      ),
      order(
        'to5r8',
        {
          title: '新增匯出 CSV 的按鈕',
          state: 'review',
          priority: 'normal',
          place: { team: teamIds.app, isLegacy: true },
          helper: ids.personal,
          helperName: 'Personal',
          branch: 'cm/personal/to5r8',
          worktree: `${HOME}/Developer/app/.claude/worktrees/cm-personal-to5r8`,
          session: '0192f7a0-0005-7000-8000-to5r80000000',
          summary: '在報表頁加上「匯出 CSV」，大型報表分批寫出。測試 8 passed。',
          changedFiles: 4,
          base: '3f9c2a1b7d4e',
        },
        45,
      ),
      order(
        'to6c3',
        {
          title: '登入失敗時保留輸入的 email',
          state: 'changes_requested',
          priority: 'high',
          round: 1,
          helper: ids.research,
          helperName: 'Research',
          branch: 'cm/research/to6c3',
          worktree: `${HOME}/Developer/app/.claude/worktrees/cm-research-to6c3`,
          session: '0192f7a0-0005-7000-8000-to6c30000000',
          waiting: { reason: 'workers_busy' },
          base: '3f9c2a1b7d4e',
        },
        90,
      ),
    ];
    jobs.push(
      order(
        'to7q1',
        {
          title: '串接付款回呼的簽章驗證',
          state: 'waiting_answer',
          priority: 'high',
          place: { team: teamIds.app, isLegacy: true },
          helper: ids.personal,
          helperName: 'Personal',
          branch: 'cm/personal/to7q1',
          worktree: `${HOME}/Developer/app/.claude/worktrees/cm-personal-to7q1`,
          session: '0192f7a0-0005-7000-8000-to7q10000000',
          base: '3f9c2a1b7d4e',
          question: {
            id: 'qk2m7x',
            to: 'owner',
            kind: 'material',
            question: '測試環境的付款回呼簽章金鑰放在哪裡？',
            options: ['用 .env.test 裡的 PAY_SIGNING_KEY', '先用假金鑰，之後再換'],
            evidence: '找不到 PAY_SIGNING_KEY；README 只寫了正式環境的設定。',
            askedAt: at(12),
          },
        },
        50,
      ),
    );
    this.specs.set('to6c3', {
      task: '登入失敗後，表單要保留使用者輸入的 email，只清空密碼。',
      criteria: '- 失敗後 email 欄位保留\n- 密碼欄位清空並取得焦點\n- 有對應的測試',
    });
    this.history.set('to6c3', [
      { kind: 'created', by: 'leader', priority: 'high', at: at(90) },
      {
        kind: 'attempt',
        worker: { helper: ids.research, name: 'Research' },
        cause: 'task',
        session: '0192f7a0-0005-7000-8000-to6c30000000',
        branch: 'cm/research/to6c3',
        base: '3f9c2a1b7d4e',
        head: '8a1d0c4e2f6b',
        startedAt: at(88),
        endedAt: at(70),
        outcome: 'review',
        report: '## 做了什麼\n失敗後保留 email。\n\n## 驗證\n`pnpm test login`：通過。',
        changedFiles: 2,
        commits: ['8a1d0c4 Keep the email after a failed sign-in'],
        workedSeconds: 1080,
        tokens: { input: 48_200, output: 6_100 },
      },
      {
        kind: 'review',
        round: 1,
        by: 'leader',
        verdict: 'sent_back',
        text: '- 密碼欄位沒有取得焦點\n- 少了失敗後的測試',
        commit: '8a1d0c4e2f6b',
        at: at(60),
      },
    ]);
    const more = orderSamples(now);
    for (const [id, spec] of more.specs) this.specs.set(id, spec);
    for (const [id, entries] of more.history) this.history.set(id, entries);
    return [...jobs, ...more.jobs];
  }

  private create(
    leader: InstanceId,
    folder: string,
    task: TeamNewTask,
    index: number,
    earlier: TeamJob[],
  ): TeamJob {
    if (!task.title.trim() || !task.task.trim()) {
      this.host.runtime.fail('invalid_request', 'a task needs a title and a text');
    }
    const jobs = this.host.jobs();
    const id = newId((candidate) => jobs.some((job) => job.id === candidate));
    const number =
      1 + Math.max(0, ...jobs.filter((job) => job.leader === leader).map((job) => job.number));
    const dependsOn = (task.dependsOn ?? []).map((reference) => {
      if (reference.startsWith('#')) {
        const earlierJob = earlier[Number(reference.slice(1)) - 1];
        return (
          earlierJob?.id ??
          this.host.runtime.fail(
            'invalid_request',
            `${reference} names no earlier task of this call`,
          )
        );
      }
      const number = Number(reference.replace(/^[Tt]-/, ''));
      const found = jobs.find(
        (job) => job.id === reference || (job.leader === leader && job.number === number),
      );
      return (
        found?.id ?? this.host.runtime.fail('invalid_request', `there is no task ${reference}`)
      );
    });
    const now = this.host.runtime.timestamp();
    const job: TeamJob = {
      id,
      leader,
      number,
      priority: task.priority ?? 'normal',
      rank: Date.parse(now) * 1024 + index,
      ...(isAnyone(task.eligibility) ? {} : { eligibility: task.eligibility }),
      ...(dependsOn.length > 0 ? { dependsOn } : {}),
      folder,
      base: task.base ?? 'HEAD',
      helperName: '',
      title: task.title.trim(),
      state: 'queued',
      branch: '',
      worktree: '',
      ...(task.model ? { model: task.model } : {}),
      ...(task.effort ? { effort: task.effort } : {}),
      createdAt: now,
      updatedAt: now,
    };
    this.specs.set(id, { task: task.task, ...(task.criteria ? { criteria: task.criteria } : {}) });
    this.append(id, { kind: 'created', by: 'user', priority: job.priority, at: now });
    this.host.add(job);
    return job;
  }

  private review(job: TeamJob, verdict: 'accepted' | 'sent_back', text: string): void {
    const rounds = (this.history.get(job.id) ?? []).filter((entry) => entry.kind === 'review');
    this.append(job.id, {
      kind: 'review',
      round: rounds.length + 1,
      by: 'user',
      verdict,
      text,
      at: this.host.runtime.timestamp(),
    });
  }

  /** Names who took a reassigned task over on its change of hands, once it starts. */
  private tookOver(id: string, worker: { helper: string | undefined; name: string }): void {
    const entries = this.history.get(id) ?? [];
    const last = entries.findLast((entry) => entry.kind === 'reassigned');
    if (last?.kind !== 'reassigned' || last.to) return;
    this.history.set(
      id,
      entries.map((entry) => (entry === last ? { ...last, to: worker } : entry)),
    );
  }

  /**
   * A task's history, starting with how it was made: a team's task the mock seeded has no
   * entry of its own, so it starts as 監工 handing it out, naming that lead as the daemon does.
   */
  private withCreated(job: TeamJob): TeamHistoryEntry[] {
    const entries = this.history.get(job.id) ?? [];
    if (!job.place?.team || entries.some((entry) => entry.kind === 'created')) return entries;
    const lead = this.host.createdLead(job);
    const created: TeamHistoryEntry = {
      kind: 'created',
      by: 'leader',
      ...(lead ? { lead } : {}),
      priority: job.priority,
      at: job.createdAt,
    };
    return [created, ...entries];
  }

  private append(id: string, entry: TeamHistoryEntry): void {
    this.history.set(id, [...(this.history.get(id) ?? []), entry]);
  }

  private queueOf(leader: InstanceId, priority: TeamPriority): TeamJob[] {
    return this.host
      .jobs()
      .filter(
        (job) => job.leader === leader && job.priority === priority && WAITING.includes(job.state),
      )
      .sort((first, second) => first.rank - second.rank);
  }

  /** Starts what may start: by priority, then rank; dependencies accepted; factory running. */
  private pump(): void {
    const jobs = this.host.jobs();
    const waiting = jobs
      .filter((job) => WAITING.includes(job.state))
      .sort(
        (first, second) =>
          PRIORITIES.indexOf(first.priority) - PRIORITIES.indexOf(second.priority) ||
          first.rank - second.rank,
      );
    for (const job of waiting) {
      // A role's task goes by its team's scheduler, whose waits the role-based teams' mock keeps.
      if (job.place?.role) continue;
      const reason = this.blocker(job);
      if (reason) {
        if (JSON.stringify(reason) !== JSON.stringify(job.waiting)) {
          this.host.update(job, { waiting: reason });
        }
        continue;
      }
      this.start(job);
    }
  }

  private blocker(job: TeamJob): TeamWaiting | undefined {
    const jobs = this.host.jobs();
    // A prerequisite cancelled, failed or deleted will not be accepted: the task cannot start.
    const dropped = (job.dependsOn ?? []).filter((id) => {
      const other = jobs.find((candidate) => candidate.id === id);
      return !other || other.state === 'cancelled' || other.state === 'failed';
    });
    if (dropped.length > 0) return { reason: 'dependency_dropped', jobs: dropped };
    const unmet = (job.dependsOn ?? []).filter(
      (id) => jobs.find((other) => other.id === id)?.state !== 'done',
    );
    if (unmet.length > 0) return { reason: 'dependencies', jobs: unmet };
    const settings = this.host.settingsOf(job.leader);
    if (!settings.factoryRunning) return { reason: 'factory_paused' };
    if (!job.helper && !job.agent && settings.helpers.length === 0) {
      return { reason: 'no_eligible_worker' };
    }
    // Like the daemon: workers out of usage are left out before anyone's room is counted.
    const quota = this.quotaWait(job);
    if (quota) return quota;
    const running = jobs.filter(
      (other) => other.leader === job.leader && RUNNING.includes(other.state),
    );
    if (running.length >= RUNNING_PER_LEADER) return { reason: 'workers_busy' };
    return undefined;
  }

  /**
   * A task only accounts may take, all of them out of usage for now: it waits for the first
   * reset. A worker that already has the task stops for a reached limit only.
   */
  private quotaWait(job: TeamJob): TeamWaiting | undefined {
    const eligible = job.eligibility;
    const named = job.helper
      ? [job.helper]
      : (eligible?.agents ?? []).length === 0 && (eligible?.kinds ?? []).length === 0
        ? (eligible?.accounts ?? [])
        : [];
    if (named.length === 0) return undefined;
    const resting = named
      .map((helper) => this.host.quotaRest(helper))
      .filter(
        (rest): rest is TeamAccountQuota =>
          rest !== undefined && (!job.helper || rest.state === 'limited'),
      );
    if (resting.length < named.length) return undefined;
    const [first] = resting.sort((a, b) => Date.parse(a.until ?? '') - Date.parse(b.until ?? ''));
    return {
      reason: 'worker_resting',
      rest: 'quota',
      ...(first?.until ? { until: first.until } : {}),
      ...(first?.window ? { window: first.window } : {}),
    };
  }

  /** Who takes a task nobody has: one it may go to with room, other than the one it left. */
  private pickHelper(job: TeamJob, helpers: readonly string[]): string | undefined {
    const named = job.eligibility?.accounts?.length ? job.eligibility.accounts : helpers;
    const left = this.leftBy.get(job.id);
    const others = named.filter((helper) => helper !== left);
    return (
      others.find((helper) => this.host.quotaRest(helper) === undefined) ?? others[0] ?? named[0]
    );
  }

  private start(job: TeamJob): void {
    const settings = this.host.settingsOf(job.leader);
    const helper = job.helper ?? this.pickHelper(job, settings.helpers);
    const entry = this.host.runtime.state.instances.find(
      (candidate) => candidate.instance.id === helper,
    );
    const name = job.helperName || entry?.instance.name || 'Helper';
    const account = slug(name);
    const sentBack = job.state === 'changes_requested';
    const isRetry = this.retried.delete(job.id);
    if (!job.helper) this.tookOver(job.id, { helper, name });
    this.leftBy.delete(job.id);
    this.host.update(job, {
      state: 'starting',
      waiting: undefined,
      helper,
      helperName: name,
      branch: job.branch || `cm/${account}/${job.id}`,
      worktree: job.worktree || `${job.folder}/.claude/worktrees/cm-${account}-${job.id}`,
    });
    this.host.runtime.schedule(START_MS, () => {
      if (job.state !== 'starting') return;
      this.host.update(job, { state: 'working', model: job.model ?? 'claude-sonnet-5-5' });
      const feedback = sentBack
        ? (this.history.get(job.id) ?? []).filter((entry) => entry.kind === 'review').at(-1)
        : undefined;
      const message = isRetry
        ? RETRY_NOTE
        : feedback?.kind === 'review'
          ? feedback.text
          : this.specs.get(job.id)?.task;
      this.host.begin(job, message);
    });
  }

  private tick(): void {
    this.pump();
    this.host.runtime.schedule(3000, () => this.tick());
  }
}
