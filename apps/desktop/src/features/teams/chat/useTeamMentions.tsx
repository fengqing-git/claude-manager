import { useTranslation } from 'react-i18next';
import type { MentionItem } from '@/features/claudeChat/mention/useMentionMenu';
import { useHostAgents, useInstances } from '@/ipc/queries';
import type { Team, TeamMemberRef } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { SeatFace } from '../lineup/SeatFace';
import { workerKey } from '../model/workers';
import { RoleAvatar } from '../roles/RoleAvatar';
import { LEAD_ROLE, roleName } from '../roles/roleName';
import styles from './LeadComposer.module.css';

/**
 * What `@` names in 監工's box besides files: the team's roles (監工 is who reads it), then
 * everyone in the team, accounts and agents, once each, with their faces as 陣容 draws them and
 * the roles they hold.
 */
export function useTeamMentions(team: Team): readonly MentionItem[] {
  const { t } = useTranslation();
  const format = useFormat();
  const { data: instances } = useInstances();
  const { data: agents } = useHostAgents();
  const roles: MentionItem[] = team.roles
    .filter((role) => role.id !== LEAD_ROLE)
    .map((role) => ({
      key: `role:${role.id}`,
      name: roleName(role, t),
      icon: <RoleAvatar team={team.id} role={role} size="xs" className={styles.mentionTile} />,
      detail: t('teams.composer.mentionRole'),
    }));
  const people = new Map<string, { worker: TeamMemberRef; name: string; roles: string[] }>();
  for (const role of team.roles) {
    for (const member of role.members) {
      const key = workerKey(member.worker);
      const known = people.get(key) ?? { worker: member.worker, name: member.name, roles: [] };
      known.roles.push(roleName(role, t));
      people.set(key, known);
    }
  }
  const members: MentionItem[] = [...people].map(([key, person]) => ({
    key: `member:${key}`,
    name: person.name,
    icon: (
      <SeatFace
        worker={person.worker}
        name={person.name}
        instances={instances}
        agents={agents}
        size="small"
        className={styles.mentionFace}
      />
    ),
    detail: format.list(person.roles),
  }));
  return [...roles, ...members];
}
