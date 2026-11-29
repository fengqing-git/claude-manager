// Phase 2's lines of a team's feed (docs/team-dispatch.md): a cross review's verdict, an
// escalation, a merge into the goal's branch or where it stopped, the final checks and a
// landing — in a task's 經過 and among the lines of a goal's conversation.
import type { TFunction } from 'i18next';
import type { TeamActivity, TeamActivityWhat } from '@/ipc/types';

export type FlowActivity = Extract<
  TeamActivityWhat,
  { kind: 'crossReviewed' | 'escalated' | 'merged' | 'mergeStopped' | 'finalChecked' | 'landed' }
>;

const FLOW_KINDS: ReadonlySet<string> = new Set([
  'crossReviewed',
  'escalated',
  'merged',
  'mergeStopped',
  'finalChecked',
  'landed',
]);

export const isFlowActivity = (what: TeamActivityWhat): what is FlowActivity =>
  FLOW_KINDS.has(what.kind);

/** What happened, as a task's 經過 says it. */
export function flowActivityWords(what: FlowActivity, t: TFunction): string {
  switch (what.kind) {
    case 'crossReviewed':
      return t(`teamsIntegration.activity.crossReviewed.${what.outcome}`, { round: what.round });
    case 'escalated':
      return what.level === 2
        ? t('teamsIntegration.activity.escalated.level2')
        : what.level >= 3
          ? t('teamsIntegration.activity.escalated.level3')
          : t('teamsIntegration.activity.escalated.other', { level: what.level });
    case 'merged':
      return t('teamsIntegration.activity.merged', { branch: what.branch });
    case 'mergeStopped':
      return what.cause === 'check_failed'
        ? t('teamsIntegration.activity.mergeStopped.check_failed')
        : t('teamsIntegration.activity.mergeStopped.conflict', { count: what.files });
    case 'finalChecked':
      return what.passed
        ? t('teamsIntegration.activity.finalChecked.passed')
        : t('teamsIntegration.activity.finalChecked.failed');
    case 'landed':
      return t('teamsIntegration.activity.landed', { into: what.into });
  }
}

/**
 * The feed's lines a goal's conversation sets among its rows: a merge that stopped, the final
 * checks and a landing. Merges that went through and reviews stay in their tasks' 經過 and the
 * branch's line under the head, so a long goal's conversation is not a list of them.
 */
export function isGoalFlowLine(entry: TeamActivity, goal: string, goalJobs: ReadonlySet<string>) {
  const kind = entry.what.kind;
  if (kind === 'mergeStopped') return entry.job !== undefined && goalJobs.has(entry.job);
  if (kind === 'finalChecked' || kind === 'landed') return entry.goal === goal;
  return false;
}
