import { useQueryClient } from '@tanstack/react-query';
import { useCallback } from 'react';
import { useTranslation } from 'react-i18next';
import { queryKeys } from '@/ipc/queryKeys';
import type { CrewMember, CrewProject, CrewTask } from '@/ipc/types';
import { showToast } from '@/ui/Toast';
import type { CrewEdits } from './edits/useCrewEdits';
import { isLastLead } from './useLeadSwitch';

/** Takes a card out, unless it works on a task now or is the last to lead, which is said at once. */
export function useRemoveMember(project: CrewProject, edits: CrewEdits) {
  const { t } = useTranslation();
  const queryClient = useQueryClient();
  return useCallback(
    (member: CrewMember) => {
      const tasks = queryClient.getQueryData<CrewTask[]>(queryKeys.crewOpenTasks(project.id));
      const isWorking = tasks?.some(
        (task) => task.member === member.id && task.state === 'working',
      );
      if (isWorking || isLastLead(project, member)) {
        showToast({
          title: isWorking
            ? t('crewLineup.stillWorking', { name: member.name })
            : t('crewLineup.needsLead'),
          tone: 'warn',
        });
        return;
      }
      edits.remove(member);
    },
    [edits, project, queryClient, t],
  );
}
