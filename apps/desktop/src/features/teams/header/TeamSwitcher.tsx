import { ChevronDown, Plus } from 'lucide-react';
import { Button, MenuTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import type { Team } from '@/ipc/types';
import { Menu, MenuItem, MenuSection, MenuSeparator } from '@/ui/Menu';
import { TeamMark } from './TeamMark';
import styles from './TeamSwitcher.module.css';
import { useTeamName } from './teamName';

/** The team's mark and name, which open the list of teams to switch to and the way to make one. */
export function TeamSwitcher({
  team,
  teams,
  onSwitch,
  onNew,
}: {
  team: Team;
  teams: readonly Team[];
  onSwitch: (team: string) => void;
  onNew: () => void;
}) {
  const { t } = useTranslation();
  const nameOf = useTeamName();
  const name = nameOf(team);
  return (
    <MenuTrigger>
      <Button className={styles.trigger} aria-label={t('teams.header.switcherLabel', { name })}>
        <TeamMark name={name} size="medium" />
        <span className={styles.name}>{name}</span>
        <ChevronDown className={styles.chevron} size={14} strokeWidth={2} aria-hidden="true" />
      </Button>
      <Menu
        aria-label={t('teams.header.teams')}
        placement="bottom start"
        onAction={(key) => {
          if (key === '__new__') onNew();
          else onSwitch(String(key));
        }}
      >
        <MenuSection
          title={t('teams.header.teams')}
          selectionMode="single"
          selectedKeys={[team.id]}
          disallowEmptySelection
        >
          {teams.map((one) => (
            <MenuItem
              key={one.id}
              id={one.id}
              textValue={nameOf(one)}
              icon={<TeamMark name={nameOf(one)} size="small" />}
            >
              {nameOf(one)}
            </MenuItem>
          ))}
        </MenuSection>
        <MenuSeparator />
        <MenuItem id="__new__" icon={<Plus />}>
          {t('teams.header.newTeam')}
        </MenuItem>
      </Menu>
    </MenuTrigger>
  );
}
