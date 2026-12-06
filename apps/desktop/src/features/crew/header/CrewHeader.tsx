import { Settings2 } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { CrewProject } from '@/ipc/types';
import { IconButton } from '@/ui/IconButton';
import type { CrewTab } from '../crewSearch';
import { DailyEntry } from '../daily/DailyEntry';
import { DecisionsEntry } from '../decisions/DecisionsEntry';
import { MachinesEntry } from '../machines/MachinesEntry';
import { PausePill } from '../pause/PausePill';
import styles from './CrewHeader.module.css';
import { CrewTabs } from './CrewTabs';
import { ProjectSwitcher } from './ProjectSwitcher';

/**
 * The top bar, on the window buttons' line: the project at the start, the two modes in the
 * middle, and at the end how much works now (the way to pause it all), the day's summary, what
 * the person decided, the machines and jobs, and the project's settings.
 */
export function CrewHeader({
  project,
  projects,
  tab,
  panel,
  isSettingsOpen,
  onTab,
  onSwitch,
  onNewProject,
  onSettings,
}: {
  project: CrewProject;
  projects: readonly CrewProject[];
  tab: CrewTab;
  panel: string;
  isSettingsOpen: boolean;
  onTab: (tab: CrewTab) => void;
  onSwitch: (project: string) => void;
  onNewProject: () => void;
  onSettings: () => void;
}) {
  const { t } = useTranslation();
  return (
    <header className={styles.header} data-tauri-drag-region>
      <div className={styles.start} data-tauri-drag-region>
        <h1 className={styles.title} tabIndex={-1} data-page-title>
          <ProjectSwitcher
            project={project}
            projects={projects}
            onSwitch={onSwitch}
            onNew={onNewProject}
          />
        </h1>
      </div>
      <CrewTabs tab={tab} panel={panel} onChange={onTab} />
      <div className={styles.end} data-tauri-drag-region>
        <PausePill />
        <DailyEntry project={project} />
        <DecisionsEntry project={project} />
        <MachinesEntry project={project} />
        <IconButton
          label={t('crew.project.settings')}
          icon={<Settings2 />}
          aria-haspopup="dialog"
          aria-expanded={isSettingsOpen}
          className={styles.settings}
          onPress={onSettings}
        />
      </div>
    </header>
  );
}
