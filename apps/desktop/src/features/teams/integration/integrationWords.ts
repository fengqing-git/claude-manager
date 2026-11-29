// What a goal's integration branch says, in the interface's words: its status in one phrase,
// what stops it and what to do, why landing was refused, and each task's merge mark. Tasks are
// named by their titles, quoted the language's way, never by their numbers.
import type { TFunction } from 'i18next';
import { taskName } from '@/features/team/orders/taskTitle';
import type {
  TeamCheckOutcome,
  TeamIntegration,
  TeamIntegrationProblem,
  TeamMergeItem,
} from '@/ipc/types';
import type { IntegrationStatus, LandRefusal } from './integrationModel';

/** A task as a sentence names it: its quoted title, else 「一個任務」. */
export function namedTask(
  id: string | null | undefined,
  titleOf: (job: string) => string | undefined,
  t: TFunction,
): string {
  const title = id ? titleOf(id) : undefined;
  return title === undefined ? t('teamsIntegration.someTask') : taskName(t, title);
}

/** The branch the goal lands in, else the integration branch's own name. */
export const workBranchOf = (integration: TeamIntegration) =>
  integration.workBranch ?? integration.branch;

export function statusWords(
  status: IntegrationStatus,
  integration: TeamIntegration,
  titleOf: (job: string) => string | undefined,
  checkName: (id: string) => string,
  t: TFunction,
): string {
  const named = (id: string | null) => namedTask(id, titleOf, t);
  const branch = workBranchOf(integration);
  switch (status.kind) {
    case 'empty':
      return t('teamsIntegration.status.empty');
    case 'waiting':
      return t('teamsIntegration.status.waiting');
    case 'queued':
      return t('teamsIntegration.status.queued', { title: named(status.job) });
    case 'syncing':
      return t('teamsIntegration.status.syncing', { branch });
    case 'merging':
      return t('teamsIntegration.status.merging', { title: named(status.job) });
    case 'checkingMerge':
      return t('teamsIntegration.status.checkingMerge', { title: named(status.job) });
    case 'checkingFinal':
      return t('teamsIntegration.status.checkingFinal');
    case 'stopped': {
      const isCheck = status.cause === 'check_failed';
      if (status.fix === null) {
        return t(
          isCheck
            ? 'teamsIntegration.status.checkFailedNoFix'
            : 'teamsIntegration.status.conflictNoFix',
          { title: named(status.job) },
        );
      }
      return t(
        isCheck ? 'teamsIntegration.status.checkFailed' : 'teamsIntegration.status.conflict',
        {
          title: named(status.job),
          fix: named(status.fix),
        },
      );
    }
    case 'mergeFailed':
      return t('teamsIntegration.status.mergeFailed', { title: named(status.job) });
    case 'passed':
      return t(
        status.hasChecks
          ? 'teamsIntegration.status.passed'
          : 'teamsIntegration.status.passedNoChecks',
        { branch },
      );
    case 'failed':
      if (status.check === null) return t('teamsIntegration.status.failed');
      return status.fix
        ? t('teamsIntegration.status.failedFix', {
            check: checkName(status.check),
            fix: named(status.fix),
          })
        : t('teamsIntegration.status.failedCheck', { check: checkName(status.check) });
    case 'landed':
      return t(
        status.landing.isFastForward
          ? 'teamsIntegration.status.landedFast'
          : 'teamsIntegration.status.landed',
        { branch: status.landing.into },
      );
  }
}

export interface ProblemWords {
  title: string;
  fix: string;
}

export function problemWords(
  problem: TeamIntegrationProblem,
  integration: TeamIntegration,
  t: TFunction,
): ProblemWords {
  const branch = workBranchOf(integration);
  return {
    title: t(`teamsIntegration.problem.${problem}.title`, { branch }),
    fix: t(`teamsIntegration.problem.${problem}.fix`, { branch }),
  };
}

/** Why landing did not happen, in a sentence that says what to do. */
export function landRefusalWords(
  refusal: LandRefusal | null,
  integration: TeamIntegration,
  t: TFunction,
): string {
  const into = workBranchOf(integration);
  if (!refusal) return t('teamsIntegration.land.reason.other');
  switch (refusal.reason) {
    case 'branch_changed':
      return refusal.branch
        ? t('teamsIntegration.land.reason.branch_changed', { branch: refusal.branch, into })
        : t('teamsIntegration.land.reason.branchChangedNone', { into });
    case 'dirty':
    case 'conflict':
      return t(`teamsIntegration.land.reason.${refusal.reason}`, {
        count: refusal.count,
        into,
      });
    default:
      return t(`teamsIntegration.land.reason.${refusal.reason}`, { into });
  }
}

/** A task's place in its goal's merge queue, as a mark: 排隊合併, 衝突 2 個檔案… */
export function mergeMarkWord(item: Pick<TeamMergeItem, 'state' | 'conflictFiles'>, t: TFunction) {
  if (item.state === 'conflict') {
    return t('teamsIntegration.mark.conflict', { count: item.conflictFiles?.length ?? 0 });
  }
  return t(`teamsIntegration.mark.${item.state}`);
}

export function checkOutcomeWord(outcome: TeamCheckOutcome, t: TFunction): string {
  return t(`teamsIntegration.checks.outcome.${outcome}`);
}
