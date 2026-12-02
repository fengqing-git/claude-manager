import { useCallback } from 'react';
import { useTranslation } from 'react-i18next';
import type { CrewMember, CrewProject } from '@/ipc/types';
import { showToast } from '@/ui/Toast';
import type { CrewEdits } from './edits/useCrewEdits';

/** Whether taking `member` out, or making it a plain member, would leave nobody to lead. */
export function isLastLead(project: Pick<CrewProject, 'members'>, member: CrewMember): boolean {
  return (
    member.isLead === true && !project.members.some((each) => each.isLead && each.id !== member.id)
  );
}

/** Makes an account's card a lead, or a plain member again unless it is the last lead. */
export function useLeadSwitch(project: CrewProject, edits: CrewEdits) {
  const { t } = useTranslation();
  return useCallback(
    (member: CrewMember, isLead: boolean) => {
      if (!isLead && isLastLead(project, member)) {
        showToast({ title: t('crewLineup.needsLead'), tone: 'warn' });
        return;
      }
      edits.patch(member.id, { isLead: isLead || undefined });
    },
    [edits, project, t],
  );
}
