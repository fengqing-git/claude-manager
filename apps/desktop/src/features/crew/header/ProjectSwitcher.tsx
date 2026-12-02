import { ChevronDown, Plus } from 'lucide-react';
import { Button, MenuTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import type { CrewProject } from '@/ipc/types';
import { Menu, MenuItem, MenuSection, MenuSeparator } from '@/ui/Menu';
import { ProjectMark } from './ProjectMark';
import styles from './ProjectSwitcher.module.css';
import { useProjectName } from './projectName';

/** The project's mark and name, which open the list to switch to and the way to make one. */
export function ProjectSwitcher({
  project,
  projects,
  onSwitch,
  onNew,
}: {
  project: CrewProject;
  projects: readonly CrewProject[];
  onSwitch: (project: string) => void;
  onNew: () => void;
}) {
  const { t } = useTranslation();
  const nameOf = useProjectName();
  const name = nameOf(project);
  return (
    <MenuTrigger>
      <Button className={styles.trigger} aria-label={t('crew.project.switcher', { name })}>
        <ProjectMark name={name} size="medium" />
        <span className={styles.name}>{name}</span>
        <ChevronDown className={styles.chevron} size={14} strokeWidth={2} aria-hidden="true" />
      </Button>
      <Menu
        aria-label={t('crew.project.list')}
        placement="bottom start"
        onAction={(key) => {
          if (key === '__new__') onNew();
          else onSwitch(String(key));
        }}
      >
        <MenuSection
          title={t('crew.project.list')}
          selectionMode="single"
          selectedKeys={[project.id]}
          disallowEmptySelection
        >
          {projects.map((one) => (
            <MenuItem
              key={one.id}
              id={one.id}
              textValue={nameOf(one)}
              icon={<ProjectMark name={nameOf(one)} size="small" />}
            >
              {nameOf(one)}
            </MenuItem>
          ))}
        </MenuSection>
        <MenuSeparator />
        <MenuItem id="__new__" icon={<Plus />}>
          {t('crew.project.new')}
        </MenuItem>
      </Menu>
    </MenuTrigger>
  );
}
