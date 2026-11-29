// A member's record (成績, docs/team-dispatch.md〈成績〉) as its popover shows it: one line per kind
// of work it has done, grouped by the class of model it ran on, with what the scheduler makes of
// it — not counted yet below three tasks, or able by its record though not strong at the kind.
import type { TFunction } from 'i18next';
import type { ProfileClass, TeamMemberRef, TeamOutcomeStat } from '@/ipc/types';
import type { Format } from '@/lib/useFormat';
import { WORK_KINDS } from '../dispatch/defaults';
import { workerKey } from '../model/workers';

export interface OutcomeGroup {
  class: ProfileClass;
  stats: TeamOutcomeStat[];
}

/** What the record means for dispatch: counted and able though not strong, or not counted yet. */
export type OutcomeNote = 'capableByRecord' | 'tooFew' | null;

const tasksOf = (stats: readonly TeamOutcomeStat[]) =>
  stats.reduce((sum, stat) => sum + stat.tasks, 0);

/**
 * The member's records by class (the class it ran most first), each kind once: those counted
 * first, then by how many tasks, then in the app's order of kinds.
 */
export function memberOutcomes(
  stats: readonly TeamOutcomeStat[] | null | undefined,
  worker: TeamMemberRef,
): OutcomeGroup[] {
  const key = workerKey(worker);
  const groups = new Map<ProfileClass, TeamOutcomeStat[]>();
  for (const stat of stats ?? []) {
    if (workerKey(stat.worker) !== key) continue;
    groups.set(stat.class, [...(groups.get(stat.class) ?? []), stat]);
  }
  return [...groups]
    .map(([group, list]) => ({
      class: group,
      stats: [...list].sort(
        (first, second) =>
          Number(second.capability !== undefined) - Number(first.capability !== undefined) ||
          second.tasks - first.tasks ||
          WORK_KINDS.indexOf(first.kind) - WORK_KINDS.indexOf(second.kind),
      ),
    }))
    .sort((first, second) => tasksOf(second.stats) - tasksOf(first.stats));
}

export function outcomeNote(stat: TeamOutcomeStat): OutcomeNote {
  if (stat.capability === undefined) return 'tooFew';
  return stat.isCapable && !stat.isStrong ? 'capableByRecord' : null;
}

/** Average rounds from tenths, as people say them: 「1.3 輪」, 「1 輪」 when whole. */
export function roundsWord(tenths: number, locale: string): string {
  return new Intl.NumberFormat(locale, { maximumFractionDigits: 1 }).format(
    Math.max(0, tenths) / 10,
  );
}

/** The facts of one kind's record: first-pass rate, average rounds, average time. */
export function outcomeFacts(stat: TeamOutcomeStat, t: TFunction, format: Format): string[] {
  const facts = [
    t('teamsLearning.outcomes.firstPass', {
      percent: Math.min(100, Math.max(0, stat.firstPassPercent)),
    }),
    t('teamsLearning.outcomes.rounds', { rounds: roundsWord(stat.roundsTenths, format.locale) }),
  ];
  if (stat.averageMinutes !== undefined) {
    facts.push(
      t('teamsLearning.outcomes.minutes', {
        time: format.duration(Math.max(1, stat.averageMinutes) * 60_000),
      }),
    );
  }
  return facts;
}
