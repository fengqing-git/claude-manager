import { useInstances, useTeamSettingsOf } from '@/ipc/queries';
import type { InstanceView, TeamSettings } from '@/ipc/types';

export interface Leader {
  view: InstanceView;
  settings: TeamSettings;
}

/** The accounts that hand out tasks, in the account list's order, with their settings. */
export function useLeaders(): Leader[] {
  const { data: instances } = useInstances();
  const views = instances ?? [];
  const settings = useTeamSettingsOf(views.map((view) => view.instance.id));
  return views.flatMap((view, index) => {
    const own = settings[index];
    return own?.enabled ? [{ view, settings: own }] : [];
  });
}

export const isRunning = (settings: Pick<TeamSettings, 'factoryRunning'>): boolean =>
  settings.factoryRunning;
