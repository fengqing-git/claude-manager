import type { ReactNode } from 'react';
import { MenuTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import type { CrewMember, CrewProject, TeamMemberRef } from '@/ipc/types';
import { Menu, MenuItem } from '@/ui/Menu';
import { useMemberStanding } from '../chat/useCrewMentions';
import { workerKey } from '../model/workers';
import { MemberAvatar } from '../people/MemberAvatar';

/** The cards a task may be handed to: every member but 駕駛員, `exclude` aside. */
export function movableTo(project: CrewProject, exclude?: string): CrewMember[] {
  return project.members.filter((member) => member.isLead !== true && member.id !== exclude);
}

/**
 * Hands tasks to another member: each with who does its work, how it stands and what room it
 * has. `children` is the button that opens it.
 */
export function MoveMenu({
  project,
  exclude,
  avoid,
  onPick,
  isOpen,
  onOpenChange,
  children,
}: {
  project: CrewProject;
  exclude?: string | undefined;
  /** An account or agent whose cards come last: what stopped the task is its own. */
  avoid?: TeamMemberRef | undefined;
  onPick: (member: CrewMember) => void;
  isOpen?: boolean;
  onOpenChange?: (isOpen: boolean) => void;
  children: ReactNode;
}) {
  const { t } = useTranslation();
  const standing = useMemberStanding(project);
  const isAvoided = (member: CrewMember) =>
    avoid !== undefined && workerKey(member.worker) === workerKey(avoid);
  const members = movableTo(project, exclude).toSorted(
    (a, b) => Number(isAvoided(a)) - Number(isAvoided(b)),
  );
  return (
    <MenuTrigger isOpen={isOpen} onOpenChange={onOpenChange}>
      {children}
      <Menu
        aria-label={t('crewRail.actions.moveTo')}
        placement="top start"
        onAction={(id) => {
          const member = members.find((each) => each.id === id);
          if (member) onPick(member);
        }}
      >
        {members.map((member) => (
          <MenuItem
            key={member.id}
            id={member.id}
            textValue={member.name}
            icon={<MemberAvatar project={project.id} member={member} size={20} />}
            detail={`${member.workerName} · ${standing(member)}`}
          >
            {member.name}
          </MenuItem>
        ))}
      </Menu>
    </MenuTrigger>
  );
}
