// Each goal's integration branch as the daemon answers for it (docs/team-dispatch.md〈整合分支與
// 合併佇列〉), close enough to try the interface on: `teams.integrations`, `teams.landGoal` with
// every refusal, `teams.retryMerge`, and the `teams.integration` event. Git is the daemon's: the
// mock only keeps what a folder looks like (its branch, files not committed, what would
// conflict), which tests set with `setFolder`.
import type { Methods } from '../../methods';
import type {
  Team,
  TeamActivity,
  TeamIntegration,
  TeamJob,
  TeamMergeItem,
  TeamMergeState,
} from '../../types';
import type { MockRuntime } from '../runtime';

type Handler<M extends keyof Methods> = (
  params: Methods[M]['params'],
) => Methods[M]['result'] | Promise<Methods[M]['result']>;

type IntegrationMethod = 'teams.integrations' | 'teams.landGoal' | 'teams.retryMerge';

/** A goal folder as `git` would find it when the person lands. */
export interface MockFolder {
  /** The branch it is on; null off any branch. */
  branch: string | null;
  /** Files changed and not committed, staged ones included. */
  dirty: readonly string[];
  /** Files that would not merge cleanly with the integration branch. */
  conflict: readonly string[];
  /** The work branch has commits the integration branch lacks: landing makes a merge commit. */
  hasDiverged: boolean;
}

/** What the integration mock needs of the teams' mock. */
export interface IntegrationHost {
  runtime: MockRuntime;
  teams(): readonly Team[];
  jobs(): readonly TeamJob[];
  changeJob(id: string, patch: Partial<TeamJob>): void;
  addActivity(team: string, entry: Omit<TeamActivity, 'seq'>): void;
}

const GOAL_ID = /^o[a-z0-9]{5}$/;
const RETRYABLE: ReadonlySet<TeamMergeState> = new Set(['conflict', 'check_failed', 'failed']);
const ENDED: ReadonlySet<string> = new Set(['done', 'failed', 'cancelled']);
const BUSY: ReadonlySet<string> = new Set(['merging', 'checking']);
/** How long the mock takes over one merge, so the panel can be seen moving. */
const MERGE_MS = 1600;

const keyOf = (goal: string, repository: string) => `${goal}\n${repository}`;

/** The merge commit a landing makes on top of `head`, as a commit id. */
function mergeCommitOf(head: string): string {
  return `${head.slice(0, 32)}1a7d1a7d`.slice(0, 40);
}

export class MockIntegrations {
  private readonly branches = new Map<string, TeamIntegration>();
  private readonly folders = new Map<string, MockFolder>();

  constructor(private readonly host: IntegrationHost) {}

  handlers(): { [M in IntegrationMethod]: Handler<M> } {
    return {
      'teams.integrations': ({ team }) => {
        if (!this.host.teams().some((one) => one.id === team)) {
          this.host.runtime.fail('not_found', `team ${team} was not found`);
        }
        return structuredClone(
          [...this.branches.values()]
            .filter((one) => one.team === team)
            .sort((first, second) => first.createdAt.localeCompare(second.createdAt)),
        );
      },
      'teams.landGoal': ({ goal, repository }) => this.land(goal, repository),
      'teams.retryMerge': ({ job }) => this.retry(job),
    };
  }

  /** The branches the preview and tests start with; no event, as if they were always there. */
  seed(list: readonly TeamIntegration[]): void {
    for (const one of list)
      this.branches.set(keyOf(one.goal, one.repository), structuredClone(one));
  }

  /** What a goal folder looks like when the person lands next. */
  setFolder(repository: string, patch: Partial<MockFolder>): void {
    this.folders.set(repository, { ...this.folderOf(repository), ...patch });
  }

  /** A branch changed as the daemon changes one: kept, and every client told. */
  put(integration: TeamIntegration): TeamIntegration {
    const next = { ...integration, updatedAt: this.host.runtime.timestamp() };
    this.branches.set(keyOf(next.goal, next.repository), next);
    this.host.runtime.emit({ event: 'teams.integration', data: structuredClone(next) });
    return structuredClone(next);
  }

  find(goal: string, repository: string): TeamIntegration | undefined {
    return this.branches.get(keyOf(goal, repository));
  }

  /** The goal's branches, one per repository. */
  ofGoal(goal: string): TeamIntegration[] {
    return [...this.branches.values()].filter((one) => one.goal === goal);
  }

  private folderOf(repository: string): MockFolder {
    return (
      this.folders.get(repository) ?? {
        branch: 'main',
        dirty: [],
        conflict: [],
        hasDiverged: false,
      }
    );
  }

  private refuse(reason: string, message: string, params: Record<string, string> = {}): never {
    return this.host.runtime.fail('invalid_request', message, { reason, ...params });
  }

  private land(goal: string, repository: string): TeamIntegration {
    if (!GOAL_ID.test(goal)) {
      this.host.runtime.fail('invalid_request', 'not a goal id', { field: 'goal' });
    }
    const found = this.find(goal, repository);
    if (!found) {
      return this.host.runtime.fail('not_found', `goal ${goal} has no integration branch there`);
    }
    if (BUSY.has(found.state)) this.refuse('busy', 'the integration branch is merging or checking');
    if (found.problem === 'no_git_account') {
      this.refuse('no_git_account', 'no account of the team can change this folder');
    }
    const into = found.workBranch;
    if (!into) this.refuse('no_work_branch', 'the folder was on no branch when the goal started');
    const folder = this.folderOf(repository);
    if (folder.branch !== into) {
      this.refuse('branch_changed', `the folder is on ${folder.branch ?? 'no branch'} now`, {
        branch: folder.branch ?? '',
      });
    }
    if (folder.dirty.length > 0) {
      this.refuse('dirty', 'the folder has changes that are not committed', {
        files: folder.dirty.join('\n'),
      });
    }
    const merged = found.items.filter((item) => item.state === 'merged').length;
    // The work branch has the head already: landed as it is, or the merge commit landing made.
    const hasAll = found.landed?.commit === found.head || found.synced === found.head;
    if (!found.head || merged === 0 || hasAll) {
      this.refuse('nothing_to_land', `${into} already has everything of ${found.branch}`);
    }
    if (folder.conflict.length > 0) {
      this.refuse('conflict', `${found.branch} does not merge cleanly into ${into}`, {
        files: folder.conflict.join('\n'),
      });
    }
    const now = this.host.runtime.timestamp();
    // A merge commit goes on the integration branch too, as the daemon moves it: the head is
    // past what is recorded as landed, which stays the commit that was merged.
    const landedAt = folder.hasDiverged ? mergeCommitOf(found.head) : found.head;
    const landed = this.put({
      ...found,
      state: 'landed',
      head: landedAt,
      synced: landedAt,
      landed: {
        into,
        commit: found.head,
        ...(folder.hasDiverged ? {} : { isFastForward: true }),
        at: now,
      },
      worktree: undefined,
    });
    this.host.addActivity(found.team, { at: now, goal, what: { kind: 'landed', into } });
    return landed;
  }

  private retry(id: string): TeamJob {
    const job = this.host.jobs().find((one) => one.id === id);
    if (!job) return this.host.runtime.fail('not_found', `task ${id} was not found`);
    const branch = [...this.branches.values()].find((one) =>
      one.items.some((item) => item.job === id),
    );
    const item = branch?.items.find((one) => one.job === id);
    if (!branch || !item || !RETRYABLE.has(item.state)) {
      return this.refuse('not_retryable', 'the task has no merge that stopped');
    }
    // A merge, a check or a task's start holds the branch: a moment later it takes the retry.
    if (BUSY.has(branch.state)) this.refuse('busy', 'the integration branch is busy; try again');
    const open = item.integrationJob
      ? this.host.jobs().find((one) => one.id === item.integrationJob)
      : undefined;
    if (open && !ENDED.has(open.state)) {
      this.host.changeJob(open.id, {
        state: 'cancelled',
        updatedAt: this.host.runtime.timestamp(),
      });
    }
    const queued: TeamMergeItem = {
      job: item.job,
      state: 'queued',
      commit: item.commit,
      queuedAt: item.queuedAt,
      at: this.host.runtime.timestamp(),
    };
    this.setItem(branch, queued, 'merging');
    this.host.runtime.schedule(MERGE_MS, () =>
      this.finishMerge(branch.goal, branch.repository, id),
    );
    const changed = this.host.jobs().find((one) => one.id === id) ?? job;
    return structuredClone(changed);
  }

  /** The retried merge goes through: the item is in, the branch moves on. */
  private finishMerge(goal: string, repository: string, id: string): void {
    const branch = this.find(goal, repository);
    const item = branch?.items.find((one) => one.job === id);
    if (!branch || (item?.state !== 'queued' && item?.state !== 'merging')) return;
    const head = `${id}`.padEnd(40, 'f').slice(0, 40);
    const done: TeamMergeItem = {
      job: id,
      state: 'merged',
      commit: item.commit,
      queuedAt: item.queuedAt,
      at: this.host.runtime.timestamp(),
      mergeCommit: head,
    };
    this.setItem({ ...branch, head }, done, this.stateAfter(branch, id));
    const job = this.host.jobs().find((one) => one.id === id);
    this.host.addActivity(branch.team, {
      at: this.host.runtime.timestamp(),
      goal,
      job: id,
      ...(job?.place?.role ? { role: job.place.role } : {}),
      what: { kind: 'merged', branch: branch.branch },
    });
  }

  /**
   * The preview's integration task reports and Claude Manager accepts it: the merge it resolved
   * is in, and the branch goes on.
   */
  resolve(integrationJob: string): void {
    const task = this.host.jobs().find((one) => one.id === integrationJob);
    const target = task?.place?.integrates;
    if (!task || !target || ENDED.has(task.state)) return;
    const branch = [...this.branches.values()].find((one) =>
      one.items.some((item) => item.job === target.job),
    );
    const item = branch?.items.find((one) => one.job === target.job);
    if (!branch || !item || !RETRYABLE.has(item.state)) return;
    const now = this.host.runtime.timestamp();
    this.host.changeJob(task.id, {
      state: 'done',
      step: undefined,
      summary: 'Merged the accepted commit and kept both sides of the two files.',
      runEndedAt: now,
      updatedAt: now,
    });
    this.setItem(branch, { ...item, state: 'merging', at: now }, 'merging');
    this.host.runtime.schedule(MERGE_MS, () =>
      this.finishMerge(branch.goal, branch.repository, target.job),
    );
  }

  /** Where the branch stands once `id` moved on: still stopped on another item, else idle. */
  private stateAfter(branch: TeamIntegration, id: string): TeamIntegration['state'] {
    return branch.items.some((one) => one.job !== id && RETRYABLE.has(one.state))
      ? 'conflict'
      : 'idle';
  }

  /** An item changed: on the branch, on its task, and told to every client. */
  private setItem(
    branch: TeamIntegration,
    item: TeamMergeItem,
    state: TeamIntegration['state'],
  ): void {
    this.put({
      ...branch,
      state,
      items: branch.items.map((one) => (one.job === item.job ? item : one)),
    });
    const job = this.host.jobs().find((one) => one.id === item.job);
    if (job?.place) {
      this.host.changeJob(job.id, {
        place: { ...job.place, merge: item },
        ...(item.state === 'merged' && job.noteKind === 'merge_conflict'
          ? { noteKind: undefined }
          : {}),
      });
    }
  }
}
