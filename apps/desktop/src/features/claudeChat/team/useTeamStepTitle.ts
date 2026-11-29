import { useCallback } from 'react';
import { useTranslation } from 'react-i18next';
import { useFormat } from '@/lib/useFormat';
import type { ToolChild } from '../chatModel';
import { type KnownJob, teamStepTitle } from './teamTools';
import { useTaskLookup } from './useTaskLookup';

/** Team steps in the words of the task list: the task's title, as it is now. */
export function useTeamStepTitle(tabId?: string): (item: ToolChild, isLive: boolean) => string {
  const { t } = useTranslation();
  const format = useFormat();
  const find = useTaskLookup(tabId);
  return useCallback(
    (item, isLive) => {
      const known = (ref: string): KnownJob | null => {
        const job = find(ref);
        return job ? { title: job.title } : null;
      };
      return teamStepTitle(item, isLive, t, { known, list: format.list });
    },
    [t, format, find],
  );
}
