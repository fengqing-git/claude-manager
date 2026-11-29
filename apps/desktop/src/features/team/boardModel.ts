import type {
  HostAgent,
  InstanceId,
  TeamAcceptance,
  TeamJob,
  TeamPriority,
  TeamQuestionTo,
  TeamWaitReason,
} from '@/ipc/types';
import { collaboratorKey } from './collaborator';
import {
  compareQueue,
  eligibilityOf,
  eligibleKeys,
  hasWorker,
  involves,
  isLateAnswer,
  isOpenToAnyone,
  isWaiting,
  priorityOf,
  priorityRank,
  projectOf,
  taskNumber,
  unknownWaitReason,
} from './orders/orderModel';
import { questionOf } from './question/question';

/** One section per state the list groups by, in the order it shows them. */
export type BoardSection =
  | 'attention'
  | 'running'
  | 'review'
  | 'changes'
  | 'paused'
  | 'queued'
  | 'done'
  | 'failed'
  | 'cancelled';

/**
 * What needs the person first, then what is moving, then the short groups; the queue, which can
 * hold hundreds, comes after every short group; what ended folds away at the end.
 */
export const SECTIONS: readonly BoardSection[] = [
  'attention',
  'running',
  'review',
  'changes',
  'paused',
  'failed',
  'queued',
  'done',
  'cancelled',
];

/** Groups of ended tasks, folded until asked for. */
export const ENDED: ReadonlySet<BoardSection> = new Set(['done', 'cancelled']);

/** What, beyond a task itself, says whether it waits on the person. */
export interface BoardContext {
  /** Main accounts whose dispatching is paused. */
  pausedLeaders: ReadonlySet<InstanceId>;
  /** Conversations this window shows, which hear their tasks' news. */
  openConversations: ReadonlySet<string>;
  /** Background acceptance runs that stopped (held by the loop guard, or failed), by conversation. */
  stoppedReviews: ReadonlyMap<string, TeamAcceptance>;
  /** The time, to the minute, for how long a question has waited. */
  now: number;
  /**
   * The open suggestion cards of the tasks' teams, by id, once read: a task on a card the person
   * put aside asks nothing of them now. Unknown, every such task is taken at its word.
   */
  openCards?: ReadonlySet<string>;
}

export const NO_CONTEXT: BoardContext = {
  pausedLeaders: new Set(),
  openConversations: new Set(),
  stoppedReviews: new Map(),
  now: 0,
};

/** Why a task waits on the person, for the short phrase on its row and the sentence above it. */
export type NeedsYou =
  | { kind: 'question'; to: TeamQuestionTo }
  /** What it waits on was cancelled, failed or deleted: it cannot start as it stands. */
  | { kind: 'dependencyDropped' }
  | { kind: 'failed' }
  | { kind: 'noEligibleWorker' }
  | { kind: 'workerUnavailable' }
  | { kind: 'noConversation' }
  | { kind: 'reviewStopped'; run: TeamAcceptance }
  /** Its background review waits while its conversation is in the main account's 桌面版. */
  | { kind: 'inDesktop' }
  | { kind: 'unreviewed' };

/** The pick that stands for tasks open to anyone in the collaborator filter. */
export const OPEN_TO_ANYONE = '__anyone__';

export interface BoardFilters {
  leader: InstanceId | null;
  /** A collaborator's key (an account's id or `agent:<id>`), or `OPEN_TO_ANYONE`. */
  helper: string | null;
  section: BoardSection | null;
  priority: TeamPriority | null;
  /** A project folder, as `projectOf` names it. */
  project: string | null;
  /** Only the tasks one conversation handed out (its Claude Code session id). */
  conversation: string | null;
  /** Words to find in a title, a task number or a branch. */
  query: string;
}

export const NO_FILTERS: BoardFilters = {
  leader: null,
  helper: null,
  section: null,
  priority: null,
  project: null,
  conversation: null,
  query: '',
};

export const hasFilters = (filters: BoardFilters): boolean =>
  filters.leader !== null ||
  filters.helper !== null ||
  filters.section !== null ||
  filters.priority !== null ||
  filters.project !== null ||
  filters.conversation !== null ||
  filters.query.trim() !== '';

/** Whether a task's wait is the person's to resolve: nobody it may go to can take it. */
function waitNeedsYou(job: TeamJob, context: BoardContext): NeedsYou | null {
  const reason: TeamWaitReason | undefined = job.waiting?.reason;
  if (reason === undefined) return null;
  switch (reason) {
    case 'no_eligible_worker':
      return { kind: 'noEligibleWorker' };
    case 'worker_unavailable':
      return { kind: 'workerUnavailable' };
    case 'dependency_dropped':
      return { kind: 'dependencyDropped' };
    // Nobody in its team can take it until the person acts on the suggestion card; one they
    // put aside asks nothing more.
    case 'needs_owner': {
      const card = job.place?.placement?.suggestion;
      const isOpen = !context.openCards || (card !== undefined && context.openCards.has(card));
      return isOpen ? { kind: 'noEligibleWorker' } : null;
    }
    // Both pass by themselves: routed again soon, or a running task ends.
    case 'role_empty':
    case 'team_full':
    // It starts once the task holding its areas is merged, cancelled or failed.
    case 'area_locked':
    // It starts at midnight, or once the person raises the team's daily hours.
    case 'budget_reached':
    case 'dependencies':
    case 'factory_paused':
    case 'workers_busy':
    case 'rate_limited':
    case 'worker_resting':
    // It starts by itself once this Mac has fewer files open; the notification said so.
    case 'open_files_limit':
      return null;
    default:
      return unknownWaitReason(reason);
  }
}

/**
 * Only what the person must act on: a question for them (or one the main account has left
 * unanswered for long), a failure not cleaned up, a task no one it may go to can take, a review
 * nothing will do (no conversation to do it, its background run stopped or waits for 桌面版 to
 * close, or dispatching paused with its conversation closed). A review the main account is about
 * to do is not theirs.
 */
export function needsYouReason(job: TeamJob, context: BoardContext = NO_CONTEXT): NeedsYou | null {
  const question = questionOf(job);
  if (question) {
    return question.to === 'owner' || isLateAnswer(question, context.now)
      ? { kind: 'question', to: question.to }
      : null;
  }
  if (job.state === 'failed') return job.cleaned ? null : { kind: 'failed' };
  if (isWaiting(job.state)) return waitNeedsYou(job, context);
  if (job.state !== 'review' || job.reviewing) return null;
  if (!job.conversation) return { kind: 'noConversation' };
  const run = context.stoppedReviews.get(job.conversation);
  if (run?.reason === 'conversation_in_desktop') return { kind: 'inDesktop' };
  if (run) return { kind: 'reviewStopped', run };
  const isHeard = context.openConversations.has(job.conversation);
  return context.pausedLeaders.has(job.leader) && !isHeard ? { kind: 'unreviewed' } : null;
}

export const needsYou = (job: TeamJob, context: BoardContext = NO_CONTEXT): boolean =>
  needsYouReason(job, context) !== null;

/** A stage a task can be in: every section but 需要你處理, which cuts across them. */
export type BoardStage = Exclude<BoardSection, 'attention'>;

/**
 * Where a task is in the queue's flow, whatever waits on the person: what its state chip counts
 * and what the sidebar's mark says, so the two always agree.
 */
export function stageOf(job: TeamJob): BoardStage {
  const state = job.state;
  switch (state) {
    case 'starting':
    case 'working':
    case 'pausing':
    // A question for the main account is part of the work under way.
    case 'waiting_answer':
      return 'running';
    case 'changes_requested':
      return 'changes';
    case 'queued':
    case 'review':
    case 'paused':
    case 'failed':
    case 'done':
    case 'cancelled':
      return state;
    default:
      return unknownState(state);
  }
}

/**
 * A task that is starting but waits for its turn to make its worktree (排隊中): one at a time per
 * repository, a few at once in all of them. It stays among the work under way, said as queued.
 */
export const isWorktreeQueued = (job: Pick<TeamJob, 'state' | 'noteKind'>): boolean =>
  job.state === 'starting' && job.noteKind === 'worktree_queued';

/** The group a task is listed in: what needs the person first, else its stage. */
export function sectionOf(job: TeamJob, context: BoardContext = NO_CONTEXT): BoardSection {
  return needsYou(job, context) ? 'attention' : stageOf(job);
}

/**
 * Whether a chip counts the task: 需要你處理 counts what waits on the person in any stage;
 * every other chip counts the tasks in its stage, waiting on the person or not. A task can be
 * in two chips, 待驗收 and 需要你處理, as it is both.
 */
export function inChip(job: TeamJob, chip: BoardSection, context: BoardContext = NO_CONTEXT) {
  return chip === 'attention' ? needsYou(job, context) : stageOf(job) === chip;
}

/**
 * A state this app does not know yet, from a newer daemon: loud while developing, so a new
 * state cannot slip off the board; shown among the work under way otherwise.
 */
function unknownState(state: never): BoardStage {
  if (import.meta.env.DEV) throw new Error(`The board has no group for the task state ${state}`);
  return 'running';
}

function matchesWho(
  job: TeamJob,
  who: string | null,
  agents: readonly HostAgent[] | undefined,
): boolean {
  if (who === null) return true;
  if (who === OPEN_TO_ANYONE) return !hasWorker(job) && isOpenToAnyone(eligibilityOf(job));
  return involves(job, who, agents);
}

export function filterJobs(
  jobs: readonly TeamJob[],
  filters: BoardFilters,
  agents?: readonly HostAgent[],
): TeamJob[] {
  const words = filters.query.trim().toLocaleLowerCase().split(/\s+/).filter(Boolean);
  return jobs.filter(
    (job) =>
      (filters.leader === null || job.leader === filters.leader) &&
      (filters.priority === null || priorityOf(job) === filters.priority) &&
      (filters.project === null || projectOf(job) === filters.project) &&
      (filters.conversation === null || job.conversation === filters.conversation) &&
      matchesWho(job, filters.helper, agents) &&
      words.every(
        (word) =>
          job.title.toLocaleLowerCase().includes(word) ||
          job.branch.toLocaleLowerCase().includes(word) ||
          taskNumber(job).toLocaleLowerCase().includes(word),
      ),
  );
}

const created = (job: TeamJob) => Date.parse(job.createdAt);
const started = (job: TeamJob) => Date.parse(job.runStartedAt ?? job.createdAt);
const ended = (job: TeamJob) => Date.parse(job.runEndedAt ?? job.updatedAt);
const byPriority = (a: TeamJob, b: TeamJob) =>
  priorityRank(priorityOf(a)) - priorityRank(priorityOf(b));

const isUrgent = (job: TeamJob) => (priorityOf(job) === 'urgent' ? 0 : 1);

/** How each section orders its tasks; 緊急 comes first in every group. */
const ORDER: Record<BoardSection, (a: TeamJob, b: TeamJob) => number> = {
  attention: (a, b) => byPriority(a, b) || ended(b) - ended(a),
  running: (a, b) => isUrgent(a) - isUrgent(b) || started(a) - started(b),
  review: (a, b) => byPriority(a, b) || ended(a) - ended(b),
  changes: (a, b) => byPriority(a, b) || ended(a) - ended(b),
  paused: (a, b) => byPriority(a, b) || created(a) - created(b),
  queued: compareQueue,
  done: (a, b) => ended(b) - ended(a),
  failed: (a, b) => ended(b) - ended(a),
  cancelled: (a, b) => ended(b) - ended(a),
};

export function boardSections(
  jobs: readonly TeamJob[],
  context: BoardContext = NO_CONTEXT,
): Record<BoardSection, TeamJob[]> {
  const sections = Object.fromEntries(SECTIONS.map((section) => [section, [] as TeamJob[]]));
  for (const job of jobs) {
    const section = sectionOf(job, context);
    const group = sections[section];
    if (!group && import.meta.env.DEV) throw new Error(`The board shows no group ${section}`);
    (group ?? sections.running)?.push(job);
  }
  for (const section of SECTIONS) sections[section]?.sort(ORDER[section]);
  return sections as Record<BoardSection, TeamJob[]>;
}

/**
 * How many tasks each chip counts, whatever the filters: each stage counts all of its tasks, and
 * 需要你處理 counts, across the stages, those waiting on the person.
 */
export function stateCounts(
  jobs: readonly TeamJob[],
  context: BoardContext = NO_CONTEXT,
): Record<BoardSection, number> {
  const counts = Object.fromEntries(SECTIONS.map((section) => [section, 0]));
  for (const job of jobs) {
    const stage = stageOf(job);
    counts[stage] = (counts[stage] ?? 0) + 1;
    if (needsYou(job, context)) counts.attention = (counts.attention ?? 0) + 1;
  }
  return counts as Record<BoardSection, number>;
}

/**
 * The sections a filter leaves, in the order the list shows them. A chosen chip keeps the tasks
 * it counts, still grouped as usual: 待驗收 shows what waits on the person among them first.
 */
export function visibleSections(
  jobs: readonly TeamJob[],
  filters: BoardFilters,
  agents?: readonly HostAgent[],
  context: BoardContext = NO_CONTEXT,
): { section: BoardSection; jobs: TeamJob[] }[] {
  const chip = filters.section;
  const kept = filterJobs(jobs, filters, agents).filter(
    (job) => chip === null || inChip(job, chip, context),
  );
  const sections = boardSections(kept, context);
  return SECTIONS.map((section) => ({ section, jobs: sections[section] })).filter(
    (entry) => entry.jobs.length > 0,
  );
}

/** The task to show when none is picked: the one that most wants a look, else work under way. */
const FIRST_LOOK = SECTIONS;

export function initialJob(
  sections: readonly { section: BoardSection; jobs: TeamJob[] }[],
): TeamJob | undefined {
  for (const section of FIRST_LOOK) {
    const first = sections.find((entry) => entry.section === section)?.jobs[0];
    if (first) return first;
  }
  return undefined;
}

/** Tasks that 全部暫停 would stop, and that 全部繼續 would carry on. */
export function bulkTargets(jobs: readonly TeamJob[]) {
  return {
    pausable: jobs.filter((job) => job.state === 'starting' || job.state === 'working'),
    resumable: jobs.filter((job) => job.state === 'paused'),
  };
}

/** Leaders, or collaborators by `collaboratorKey`, that appear on the board, for its filters. */
export function accountsIn(jobs: readonly TeamJob[], role: 'leader' | 'helper'): string[] {
  if (role === 'leader') return [...new Set(jobs.map((job) => job.leader))];
  const keys = jobs.flatMap((job) => [
    ...(hasWorker(job) ? [collaboratorKey(job)] : []),
    ...eligibleKeys(eligibilityOf(job)),
  ]);
  return [...new Set(keys)];
}

/** Every project folder the board's tasks are in. */
export function projectsIn(jobs: readonly TeamJob[]): string[] {
  return [
    ...new Set(jobs.map(projectOf).filter((folder): folder is string => folder !== null)),
  ].sort();
}
