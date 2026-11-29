// A goal's integration branches as the 協作 page reads them (docs/team-dispatch.md〈整合分支與
// 合併佇列〉): how far its merges are, what the branch is doing in one phrase, whether the
// person can land it, and why the daemon refused to.
import type {
  ApiError,
  TeamIntegration,
  TeamJob,
  TeamLanding,
  TeamMergeItem,
  TeamMergeState,
  WorkPlatform,
} from '@/ipc/types';

export type IntegrationTone = 'live' | 'ok' | 'warn' | 'danger' | 'quiet';

const ENDED: ReadonlySet<string> = new Set(['done', 'failed', 'cancelled']);
const STOPPED: ReadonlySet<TeamMergeState> = new Set(['conflict', 'check_failed']);
/**
 * How the daemon titles the debugging task a failed final check hands out: `Fix the final check
 * "<id>"`, and from phase 3 on with the platform it failed on, or `Fix the final checks on
 * <platform>` when more than one did there.
 */
const FIX_TITLE =
  /^Fix the final check(?:s on (linux|mac|windows)| "(.+?)"(?: on (linux|mac|windows))?)$/;

/** What a debugging task's title says it fixes; null for any other title. */
export function fixTitleOf(
  title: string,
): { check: string | null; platform: WorkPlatform | null } | null {
  const found = FIX_TITLE.exec(title);
  if (!found) return null;
  const platform = (found[1] ?? found[3] ?? null) as WorkPlatform | null;
  return { check: found[2] ?? null, platform };
}

/** A path as a folder compares: no trailing separator. */
const folderKey = (path: string) => path.replace(/[\\/]+$/, '');

/** Whether a task's folder is the repository's or inside it. */
function isInRepository(folder: string, repository: string): boolean {
  const inner = folderKey(folder);
  const outer = folderKey(repository);
  return inner === outer || inner.startsWith(`${outer}/`) || inner.startsWith(`${outer}\\`);
}

/** The goal's branches, one per repository, in a steady order. */
export function goalIntegrations(
  list: readonly TeamIntegration[] | null | undefined,
  goal: string,
): TeamIntegration[] {
  return (list ?? [])
    .filter((one) => one.goal === goal)
    .sort((first, second) => first.repository.localeCompare(second.repository));
}

/** Claude Manager's own tasks around a merge, which never go into the queue themselves. */
export const isFlowTask = (job: TeamJob) =>
  job.place?.integrates !== undefined || job.place?.reviews !== undefined;

export interface MergeProgress {
  merged: number;
  /** Accepted tasks in the queue and the goal's tasks there still under way. */
  total: number;
}

/** 「已合 x／y」: what is in the branch, of what the goal will bring into it. */
export function mergeProgress(
  integration: TeamIntegration,
  jobs: readonly TeamJob[] | undefined,
): MergeProgress {
  const queued = new Set(integration.items.map((item) => item.job));
  const repository = folderKey(integration.repository);
  const underway = (jobs ?? []).filter(
    (job) =>
      job.place?.goal === integration.goal &&
      folderKey(job.folder) === repository &&
      !ENDED.has(job.state) &&
      !isFlowTask(job) &&
      !queued.has(job.id),
  ).length;
  return {
    merged: integration.items.filter((item) => item.state === 'merged').length,
    total: integration.items.length + underway,
  };
}

/** The item the queue stops on: a conflict or a failed merge check, else one that failed. */
export function stoppedItem(integration: TeamIntegration): TeamMergeItem | undefined {
  return (
    integration.items.find((item) => STOPPED.has(item.state)) ??
    integration.items.find((item) => item.state === 'failed')
  );
}

export type IntegrationStatus =
  | { kind: 'empty' }
  | { kind: 'waiting' }
  | { kind: 'queued'; job: string }
  | { kind: 'syncing' }
  | { kind: 'merging'; job: string }
  | { kind: 'checkingMerge'; job: string }
  | { kind: 'checkingFinal' }
  | { kind: 'stopped'; job: string; cause: 'conflict' | 'check_failed'; fix: string | null }
  | { kind: 'mergeFailed'; job: string }
  | { kind: 'passed'; hasChecks: boolean }
  | { kind: 'failed'; check: string | null; fix: string | null }
  | { kind: 'landed'; landing: TeamLanding };

/**
 * The debugging tasks a failed final check handed out, newest first: those the daemon titled
 * after it in the goal, made since it ran (older daemons name none on the check itself).
 */
export function fixTasksByTitle(
  integration: TeamIntegration,
  jobs: readonly TeamJob[] | undefined,
): TeamJob[] {
  const check = integration.lastCheck;
  if (check?.when !== 'final' || check.outcome === 'passed') return [];
  const since = Date.parse(check.at) - 60_000;
  return (jobs ?? [])
    .filter(
      (job) =>
        job.place?.goal === integration.goal &&
        isInRepository(job.folder, integration.repository) &&
        fixTitleOf(job.title) !== null &&
        Date.parse(job.createdAt) >= since,
    )
    .sort((first, second) => second.createdAt.localeCompare(first.createdAt));
}

/**
 * The debugging task a failed final check handed out: the one the check names (`job`), else the
 * goal's task the daemon titled after that check, made since it ran.
 */
export function fixTaskOf(
  integration: TeamIntegration,
  jobs: readonly TeamJob[] | undefined,
): TeamJob | undefined {
  const check = integration.lastCheck;
  if (check?.when !== 'final' || check.outcome === 'passed') return undefined;
  if (check.job) return jobs?.find((job) => job.id === check.job);
  return fixTasksByTitle(integration, jobs)[0];
}

/** What the branch is doing, or waits for, in one phrase's worth. */
export function integrationStatus(
  integration: TeamIntegration,
  jobs: readonly TeamJob[] | undefined,
): IntegrationStatus {
  const items = integration.items;
  const busy = items.find((item) => item.state === 'merging' || item.state === 'checking');
  switch (integration.state) {
    case 'merging':
      return busy ? { kind: 'merging', job: busy.job } : { kind: 'syncing' };
    case 'checking':
      return busy?.state === 'checking'
        ? { kind: 'checkingMerge', job: busy.job }
        : { kind: 'checkingFinal' };
    case 'passed':
      return {
        kind: 'passed',
        hasChecks: (integration.lastCheck?.results.length ?? 0) > 0,
      };
    case 'failed': {
      const failed = integration.lastCheck?.results.find((result) => result.outcome !== 'passed');
      return {
        kind: 'failed',
        check: failed?.id ?? null,
        fix: fixTaskOf(integration, jobs)?.id ?? null,
      };
    }
    case 'landed':
      if (integration.landed) return { kind: 'landed', landing: integration.landed };
      break;
    default:
      break;
  }
  const stopped = stoppedItem(integration);
  if (stopped && STOPPED.has(stopped.state)) {
    return {
      kind: 'stopped',
      job: stopped.job,
      cause: stopped.state === 'check_failed' ? 'check_failed' : 'conflict',
      fix: stopped.integrationJob ?? null,
    };
  }
  if (stopped) return { kind: 'mergeFailed', job: stopped.job };
  const queued = items.find((item) => item.state === 'queued');
  if (queued) return { kind: 'queued', job: queued.job };
  if (items.length === 0) return { kind: 'empty' };
  return { kind: 'waiting' };
}

export function statusTone(status: IntegrationStatus): IntegrationTone {
  switch (status.kind) {
    case 'syncing':
    case 'merging':
    case 'checkingMerge':
    case 'checkingFinal':
      return 'live';
    case 'passed':
    case 'landed':
      return 'ok';
    case 'stopped':
    case 'failed':
      return 'warn';
    case 'mergeFailed':
      return 'danger';
    default:
      return 'quiet';
  }
}

/**
 * Whether 「合併到 <分支>」 is offered: the folder had a branch, something is merged, the branch
 * is not busy, and what landed last is not all there is. A landing that made a merge commit
 * moves the branch's head onto it, past what it records as landed: until another merge moves
 * the branch on (and out of `landed`), there is nothing new to land.
 */
export function canLand(integration: TeamIntegration): boolean {
  if (integration.state === 'merging' || integration.state === 'checking') return false;
  if (integration.state === 'landed') return false;
  if (!integration.workBranch || !integration.head) return false;
  if (!integration.items.some((item) => item.state === 'merged')) return false;
  return integration.landed?.commit !== integration.head;
}

/** Landing before the final checks passed asks once. */
export const asksBeforeLanding = (integration: TeamIntegration) => integration.state !== 'passed';

/** Paths a refusal names: one per line, or a JSON list. */
export function pathsOf(param: string | undefined): string[] {
  const text = param?.trim() ?? '';
  if (text === '') return [];
  if (text.startsWith('[')) {
    try {
      const list: unknown = JSON.parse(text);
      if (Array.isArray(list)) return list.filter((one): one is string => typeof one === 'string');
    } catch {
      // Not a list after all: one path per line.
    }
  }
  return text
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter(Boolean);
}

export type LandRefusalReason =
  | 'busy'
  | 'no_work_branch'
  | 'branch_changed'
  | 'dirty'
  | 'nothing_to_land'
  | 'conflict'
  | 'no_git_account'
  | 'git_failed';

const LAND_REASONS: ReadonlySet<string> = new Set<LandRefusalReason>([
  'busy',
  'no_work_branch',
  'branch_changed',
  'dirty',
  'nothing_to_land',
  'conflict',
  'no_git_account',
  'git_failed',
]);

export interface LandRefusal {
  reason: LandRefusalReason;
  /** With `branch_changed`: the branch the folder is on now. */
  branch: string | null;
  files: string[];
  /** How many files, when the daemon counted more than it listed. */
  count: number;
}

/** Why `teams.landGoal` refused, when it said in a way the page can put in words. */
export function landRefusalOf(error: ApiError): LandRefusal | null {
  if (error.code !== 'invalid_request') return null;
  const reason = error.params?.reason ?? '';
  if (!LAND_REASONS.has(reason)) return null;
  const files = pathsOf(error.params?.files);
  const counted = Number(error.params?.count);
  return {
    reason: reason as LandRefusalReason,
    branch: error.params?.branch?.trim() || null,
    files,
    count: Number.isInteger(counted) && counted > files.length ? counted : files.length,
  };
}

/** A commit as people read it. */
export const shortCommit = (commit: string | undefined) => (commit ?? '').slice(0, 7);
