// What automatic dispatch says, in the interface's words (docs/team-dispatch.md〈安排與理由〉):
// a kind's name, why a member got a task (「演算法 · Codex 擅長，額度約剩 70%」), which fallback
// step placed it, what a waiting task waits for, and an agent's estimate of usage left.
import type { TFunction } from 'i18next';
import { currentLanguage, languageTag } from '@/i18n';
import type {
  Team,
  TeamActivity,
  TeamFallbackStep,
  TeamJob,
  TeamPlacement,
  TeamPlacementFactor,
  TeamQuotaEstimate,
  TeamRolePreset,
  TeamWaiting,
  WorkKind,
  WorkPlatform,
} from '@/ipc/types';
import { restartClock } from '../learning/budget';
import { roleName } from '../roles/roleName';
import { isOnOpenCard, type OpenCards } from './cards';

export function kindName(kind: WorkKind, t: TFunction): string {
  return t(`teamsDispatch.kind.${kind}`);
}

export function kindHint(kind: WorkKind, t: TFunction): string {
  return t(`teamsDispatch.kindHint.${kind}`);
}

/** A list of kinds as one phrase: 「演算法、效能」. */
export function kindList(kinds: readonly WorkKind[], t: TFunction): string {
  return kinds.map((kind) => kindName(kind, t)).join(t('teamsDispatch.listJoin'));
}

/**
 * A role by its id: its name in this team, a preset's own name (a role a card would add back),
 * else 「已刪除的角色」, never the id itself.
 */
export function roleWord(team: Pick<Team, 'roles'>, role: string | undefined, t: TFunction) {
  if (!role) return '';
  const found = team.roles.find((one) => one.id === role);
  if (found) return roleName(found, t);
  return isPreset(role) ? t(`teamsPresets.${role}.name`) : t('teamsDispatch.deletedRole');
}

/** Platforms by their own names, the same in every language. */
const PLATFORMS: Readonly<Record<WorkPlatform, string>> = {
  linux: 'Linux',
  mac: 'Mac',
  windows: 'Windows',
};

const PRESET_IDS: ReadonlySet<string> = new Set([
  'lead',
  'research',
  'product',
  'architecture',
  'ui_design',
  'coding',
  'code_review',
  'testing',
  'debugging',
  'acceptance',
  'operations',
  'docs',
]);

export function isPreset(role: string): role is TeamRolePreset {
  return PRESET_IDS.has(role);
}

/** One reason a member was chosen, as a few words that follow its name. */
export function factorWord(
  factor: TeamPlacementFactor,
  kind: WorkKind | undefined,
  t: TFunction,
  titleOf: (job: string) => string | undefined = () => undefined,
  /** The member's name: an engine it already says is not said again. */
  worker = '',
): string {
  switch (factor.type) {
    case 'onlyChoice':
      return t('teamsDispatch.factor.onlyChoice');
    case 'engine': {
      const engine = t(`teamsDispatch.engine.${factor.engine}`);
      return worker.toLowerCase().includes(engine.toLowerCase())
        ? t('teamsDispatch.factor.engineNamed')
        : t('teamsDispatch.factor.engine', { engine });
    }
    case 'strength':
      return factor.kind === kind
        ? t('teamsDispatch.factor.strength')
        : t('teamsDispatch.factor.strengthOf', { kind: kindName(factor.kind, t) });
    case 'record':
      return t('teamsDispatch.factor.record', {
        percent: factor.firstPassPercent,
        count: factor.tasks,
      });
    case 'continuity': {
      const title = titleOf(factor.job);
      return title
        ? t('teamsDispatch.factor.continuity', { title })
        : t('teamsDispatch.factor.continuityAny');
    }
    case 'headroom':
      return t(
        factor.isEstimate
          ? 'teamsDispatch.factor.headroomEstimate'
          : 'teamsDispatch.factor.headroom',
        { percent: factor.percent },
      );
    case 'cost':
      return t(`teamsDispatch.factor.cost.${factor.preference}`);
    case 'platform':
      return t('teamsDispatch.factor.platform', { platform: PLATFORMS[factor.platform] });
    case 'ownerOrder':
      return t('teamsDispatch.factor.ownerOrder');
    case 'lightLoad':
      return t('teamsDispatch.factor.lightLoad');
  }
}

/**
 * 派工理由: 「{種類} · {成員} {理由，用「，」串}」; the role's name when it has no kind, and
 * 「… · 等待安排」 while no member has it yet. Null for a task from before dispatch.
 */
export function reasonSentence(
  placement: TeamPlacement | undefined,
  team: Pick<Team, 'roles'>,
  t: TFunction,
  titleOf?: (job: string) => string | undefined,
): string | null {
  if (!placement) return null;
  const head = placement.kind
    ? kindName(placement.kind, t)
    : roleWord(team, placement.role, t) || t('teamsDispatch.reason.someWork');
  if (placement.step === 'needs_owner') return t('teamsDispatch.reason.needsOwner', { head });
  const worker = placement.worker?.name;
  if (!worker) return t('teamsDispatch.reason.waiting', { head });
  const reasons = (placement.factors ?? [])
    .slice(0, 4)
    .map((factor) => factorWord(factor, placement.kind, t, titleOf, worker));
  if (reasons.length === 0) return t('teamsDispatch.reason.plain', { head, worker });
  return t('teamsDispatch.reason.sentence', {
    head,
    worker,
    reasons: reasons.join(t('teamsDispatch.reason.join')),
  });
}

/**
 * A task routed again, as the feed's line says it: 「從調研改派到程式設計」 when it changed roles,
 * else plainly 「已排入程式設計」 (a card applied, it starts in the role it waited in).
 */
export function reroutedWords(
  entry: Pick<TeamActivity, 'role' | 'what'>,
  team: Pick<Team, 'roles'>,
  t: TFunction,
): string {
  const from = entry.what.kind === 'rerouted' ? entry.what.from : undefined;
  const role = roleWord(team, entry.role, t);
  return from && from !== entry.role
    ? t('teamsDispatch.activity.reroutedFrom', { from: roleWord(team, from, t), role })
    : t('teamsDispatch.activity.placed', { role });
}

/** The marks a plan row and a task card carry for how they were placed, in this order. */
export type PlacementBadge =
  | { kind: 'related' }
  | { kind: 'borrowed'; from: string }
  | { kind: 'lead' }
  | { kind: 'needsOwner' }
  | { kind: 'owner' }
  | { kind: 'pinned'; name: string };

export function placementBadges(
  placement: TeamPlacement | undefined,
  team: Pick<Team, 'roles'>,
  t: TFunction,
): PlacementBadge[] {
  if (!placement) return [];
  const badges: PlacementBadge[] = [];
  switch (placement.step) {
    case 'related_role':
      badges.push({ kind: 'related' });
      break;
    case 'borrowed':
      badges.push({ kind: 'borrowed', from: roleWord(team, placement.role, t) });
      break;
    case 'lead':
      badges.push({ kind: 'lead' });
      break;
    case 'needs_owner':
      badges.push({ kind: 'needsOwner' });
      break;
    case 'owner':
      badges.push({ kind: 'owner' });
      break;
    default:
      break;
  }
  if (placement.isPinned && placement.worker) {
    badges.push({ kind: 'pinned', name: placement.worker.name });
  }
  return badges;
}

export function badgeWord(badge: PlacementBadge, t: TFunction): string {
  switch (badge.kind) {
    case 'related':
      return t('teamsDispatch.badge.related');
    case 'borrowed':
      return t('teamsDispatch.badge.borrowed', { role: badge.from });
    case 'lead':
      return t('teamsDispatch.badge.lead');
    case 'needsOwner':
      return t('teamsDispatch.badge.needsOwner');
    case 'owner':
      return t('teamsDispatch.badge.owner');
    case 'pinned':
      return t('teamsDispatch.badge.pinned', { name: badge.name });
  }
}

/** Which step of the fallback chain placed a task, as the task's detail says it. */
export function stepWord(
  step: TeamFallbackStep,
  placement: Pick<TeamPlacement, 'role'>,
  team: Pick<Team, 'roles'>,
  t: TFunction,
): string {
  if (step === 'borrowed') {
    return t('teamsDispatch.step.borrowed', { role: roleWord(team, placement.role, t) });
  }
  return t(`teamsDispatch.step.${step}`);
}

/**
 * What a task waits for when dispatch holds it: no member of its role can take it
 * (「角色裡沒有能接它的成員，10:42 改派」), the person's card or the card they put aside, the team at
 * its cap, the member it waits for (「等 Codex 空出名額，最晚 10:42 交給有空的成員」), or tasks that
 * change the same folders (〈範圍鎖〉, named by `titleOf`), or the team's hours for the day used
 * (「今天的工作時數已用完，00:00 起再開始」). Null for every other wait. `open`: the team's open
 * cards (`cards.ts`).
 */
export function dispatchWait(
  job: Pick<TeamJob, 'waiting' | 'state' | 'place'>,
  t: TFunction,
  clock: (at: string) => string,
  open?: OpenCards,
  titleOf?: (job: string) => string | undefined,
): string | null {
  const waiting = job.waiting;
  if (!waiting || (job.state !== 'queued' && job.state !== 'changes_requested')) return null;
  switch (waiting.reason) {
    case 'role_empty':
      return waiting.until
        ? t('teamsDispatch.wait.roleEmpty', { time: clock(waiting.until) })
        : t('teamsDispatch.wait.roleEmptySoon');
    case 'needs_owner':
      return isOnOpenCard(job, open)
        ? t('teamsDispatch.wait.needsOwner')
        : t('teamsDispatch.wait.setAside');
    case 'team_full':
      return t('teamsDispatch.wait.teamFull');
    case 'workers_busy':
      if (!waiting.worker) return null;
      return waiting.until
        ? t('teamsDispatch.wait.busyUntil', {
            name: waiting.worker.name,
            time: clock(waiting.until),
          })
        : t('teamsDispatch.wait.busy', { name: waiting.worker.name });
    case 'area_locked':
      return areaLockWords(areaHolders(waiting, titleOf), t);
    case 'budget_reached':
      return budgetWaitWords(waiting, t);
    default:
      return null;
  }
}

/** A team that used today's hours: when it starts again, on a 24-hour clock. */
export function budgetWaitWords(waiting: Pick<TeamWaiting, 'until'>, t: TFunction): string {
  return waiting.until
    ? t('teamsDispatch.wait.budgetReached', {
        time: restartClock(waiting.until, languageTag(currentLanguage())),
      })
    : t('teamsDispatch.wait.budgetReachedSoon');
}

/** The tasks holding the folders an `area_locked` task would change, as its words name them. */
export interface AreaHolders {
  /** The earliest started of them whose title is known; never shown as an id. */
  named: { job: string; title: string } | null;
  /** How many hold them. */
  count: number;
}

export function areaHolders(
  waiting: Pick<TeamWaiting, 'jobs'>,
  titleOf: (job: string) => string | undefined = () => undefined,
): AreaHolders {
  const jobs = waiting.jobs ?? [];
  const count = Math.max(jobs.length, 1);
  for (const job of jobs) {
    const title = titleOf(job);
    if (title) return { named: { job, title }, count };
  }
  return { named: null, count };
}

/**
 * 「等「X」合併：改到同樣的資料夾」, 「等「X」等 3 個任務合併：…」, or without a title 「等另一個任務
 * 合併：…」. `title` stands in for X's title, where the task's detail puts a link.
 */
export function areaLockWords(
  holders: AreaHolders,
  t: TFunction,
  title = holders.named?.title,
): string {
  const { count } = holders;
  if (!holders.named || title === undefined) {
    return count > 1
      ? t('teamsDispatch.wait.areaLockedTasks', { count })
      : t('teamsDispatch.wait.areaLockedAny');
  }
  return count > 1
    ? t('teamsDispatch.wait.areaLockedMany', { title, count })
    : t('teamsDispatch.wait.areaLocked', { title });
}

/**
 * An estimate of usage left, as 陣容 says it for an agent (「最近 7 天碰到 2 次上限，估計剩 60%」).
 * Null for an account's reading, which its usage meters already show.
 */
export function quotaWords(
  quota: TeamQuotaEstimate | undefined,
  isAgent: boolean,
  t: TFunction,
): string | null {
  if (!quota || quota.basis === 'reading') return null;
  const percent = Math.round(Math.min(100, Math.max(0, quota.leftPercent)));
  if (quota.basis === 'recent_limits' && quota.limitsThisWeek > 0) {
    return t('teamsDispatch.quota.recent', { count: quota.limitsThisWeek, percent });
  }
  return isAgent
    ? t('teamsDispatch.quota.noLimits', { percent })
    : t('teamsDispatch.quota.unread', { percent });
}
