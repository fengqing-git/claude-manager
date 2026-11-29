import type { TFunction } from 'i18next';
import type { InstanceView, Team } from '@/ipc/types';

/** A team's name; one an account's old 協作 became goes by that account until renamed. */
export function teamName(
  team: Pick<Team, 'name' | 'fromAccount'>,
  instances: readonly InstanceView[] | undefined,
  t: TFunction,
): string {
  if (team.name) return team.name;
  const from = instances?.find((view) => view.instance.id === team.fromAccount)?.instance.name;
  return t('teamsSettings.projects.fromAccount', {
    name: from ?? t('teamsSettings.projects.unknownAccount'),
  });
}
