// What finished tasks came to (docs/crew.md〈結果〉): in the work branch, done and not accepted
// there yet, or closed without being merged.
import type { TFunction } from 'i18next';
import type { CrewCounts, CrewGoal, CrewTask, CrewTaskResult } from '@/ipc/types';
import type { StateWords } from '../model/words';

/** In the order the work goes: what got there first. */
export const RESULTS = [
  'landed',
  'unlanded',
  'unmerged',
] as const satisfies readonly CrewTaskResult[];

export type ResultCounts = Readonly<Record<CrewTaskResult, number>>;

const of = ({ landed, unlanded, unmerged }: CrewCounts): ResultCounts => ({
  landed,
  unlanded,
  unmerged,
});

/** The goal's results, or with none every goal's of the project, archived ones too. */
export function resultCounts(goals: readonly CrewGoal[], goal: CrewGoal | null): ResultCounts {
  if (goal) return of(goal.counts);
  const sum = { landed: 0, unlanded: 0, unmerged: 0 };
  for (const each of goals) {
    for (const result of RESULTS) sum[result] += each.counts[result];
  }
  return sum;
}

/**
 * A closed row that was merged says whether its work reached the work branch; any other row says
 * what it always did (`null`).
 */
export function mergedWords(task: CrewTask, t: TFunction): StateWords | null {
  if (task.state !== 'closed' || task.closed?.how !== 'merged') return null;
  switch (task.result) {
    case 'landed':
      return { text: t('crewRail.results.landed'), tone: 'ok' };
    case 'unlanded':
      return { text: t('crewRail.results.unlanded'), tone: 'quiet' };
    default:
      return null;
  }
}
