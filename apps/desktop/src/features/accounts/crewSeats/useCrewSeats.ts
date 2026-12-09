import { useMemo } from 'react';
import { useTranslation } from 'react-i18next';
import { useCrewProjects } from '@/ipc/crewQueries';
import type { InstanceId } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { type CrewSeats, crewSeatsOf } from './crewSeats';

export interface CrewSeatsText extends CrewSeats {
  /** 「在 2 個專案擔任：前端、駕駛員」, or empty while it is in none. */
  text: string;
}

export function useCrewSeats(account: InstanceId): CrewSeatsText {
  const { t } = useTranslation();
  const format = useFormat();
  const { data: projects } = useCrewProjects();
  return useMemo(() => {
    const found = crewSeatsOf(projects, account);
    const text =
      found.projects.length > 0
        ? t('crew.seats.text', {
            count: found.projects.length,
            names: format.list(found.names),
          })
        : '';
    return { ...found, text };
  }, [projects, account, t, format]);
}
