import { useTranslation } from 'react-i18next';
import type { MentionItem } from '@/features/claudeChat/mention/useMentionMenu';
import { useCrewOpenTasks } from '@/ipc/crewQueries';
import type { CrewMember, CrewProject } from '@/ipc/types';
import { useNow } from '@/lib/useFormat';
import { memberWords } from '../model/words';
import { runningOf } from '../model/workers';
import { MemberAvatar } from '../people/MemberAvatar';
import { useWhen } from '../useWhen';
import { useWorkers } from '../useWorkers';
import styles from './LeadComposer.module.css';

/** How a member stands and how much of its room is taken. */
export function useMemberStanding(project: CrewProject) {
  const { t } = useTranslation();
  const { clock } = useWhen();
  const now = useNow(30_000);
  const { workerFor } = useWorkers();
  const { data: tasks } = useCrewOpenTasks(project.id);
  return (member: CrewMember): string =>
    memberWords(t, member, workerFor(member), runningOf(member, tasks ?? []), now, clock).text;
}

/**
 * What `@` names in 駕駛員's box before the files: the project's members, 駕駛員 itself aside, each
 * with how it stands and what room it has.
 */
export function useCrewMentions(project: CrewProject): readonly MentionItem[] {
  const standing = useMemberStanding(project);
  return project.members
    .filter((member) => member.isLead !== true)
    .map((member) => ({
      key: `member:${member.id}`,
      name: member.name,
      icon: (
        <MemberAvatar
          project={project.id}
          member={member}
          size={20}
          className={styles.mentionTile}
        />
      ),
      detail: `${member.workerName} · ${standing(member)}`,
    }));
}
