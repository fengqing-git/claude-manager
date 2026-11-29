import type { TFunction } from 'i18next';
import { useTranslation } from 'react-i18next';
import { useInstances } from '@/ipc/queries';
import type { InstanceView, Team } from '@/ipc/types';

/** A team's name: the person's, else 「Work 的團隊」 after the account whose 協作 it was. */
export function teamName(
  team: Pick<Team, 'name' | 'fromAccount'>,
  instances: readonly InstanceView[] | undefined,
  t: TFunction,
): string {
  if (team.name) return team.name;
  const account = instances?.find((view) => view.instance.id === team.fromAccount)?.instance.name;
  return account ? t('teams.header.legacyName', { account }) : t('teams.header.unnamed');
}

export function useTeamName(): (team: Pick<Team, 'name' | 'fromAccount'>) => string {
  const { t } = useTranslation();
  const { data: instances } = useInstances();
  return (team) => teamName(team, instances, t);
}

const segmenter = typeof Intl.Segmenter === 'function' ? new Intl.Segmenter() : null;

/** Two letters for a Latin name (「Claude Manager 開發」 → CM), else its first character. */
export function teamMonogram(name: string): string {
  const latin = name.match(/[A-Za-z0-9]+/g) ?? [];
  if (latin.length >= 2) return `${latin[0]?.[0] ?? ''}${latin[1]?.[0] ?? ''}`.toUpperCase();
  const trimmed = name.trim();
  const first = segmenter
    ? segmenter.segment(trimmed)[Symbol.iterator]().next().value?.segment
    : [...trimmed][0];
  return (first ?? '?').toLocaleUpperCase();
}
