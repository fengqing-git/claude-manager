import { useCallback } from 'react';
import { ToggleButton } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import type { CrewMember, CrewProject, CrewTask } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { MemberAvatar } from '../people/MemberAvatar';
import { useScrollEdges } from '../ui/scrollEdges';
import styles from './MemberChips.module.css';

export interface MemberUse {
  member: CrewMember;
  count: number;
}

/** The cards with tasks here, in the person's order. */
export function membersIn(
  members: readonly CrewMember[],
  tasks: readonly CrewTask[],
  goal: string | null,
): MemberUse[] {
  const counts = new Map<string, number>();
  for (const task of tasks) {
    if (!task.member || (goal !== null && task.goal !== goal)) continue;
    counts.set(task.member, (counts.get(task.member) ?? 0) + 1);
  }
  return members.flatMap((member) => {
    const count = counts.get(member.id) ?? 0;
    return count > 0 ? [{ member, count }] : [];
  });
}

/** Whose tasks to show: press one to keep only its own, again for everyone's. */
export function MemberChips({
  project,
  members,
  picked,
  onPick,
}: {
  project: CrewProject;
  members: readonly MemberUse[];
  picked: string | null;
  onPick: (member: string | null) => void;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  const edges = useScrollEdges('x');
  const ref = useCallback((element: HTMLDivElement | null) => edges(element), [edges]);
  return (
    <div ref={ref} className={styles.chips} role="toolbar" aria-label={t('crew.rail.members')}>
      {members.map(({ member, count }) => (
        <ToggleButton
          key={member.id}
          className={styles.chip}
          isSelected={picked === member.id}
          aria-label={t('crew.rail.memberChip', { name: member.name, count })}
          onChange={(isSelected) => onPick(isSelected ? member.id : null)}
        >
          <MemberAvatar project={project.id} member={member} size={20} className={styles.face} />
          <span className={styles.name}>{member.name}</span>
          <span className={styles.count}>{format.number(count)}</span>
        </ToggleButton>
      ))}
    </div>
  );
}
