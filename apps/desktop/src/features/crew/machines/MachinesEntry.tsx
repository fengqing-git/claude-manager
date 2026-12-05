import { Server } from 'lucide-react';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useCrewJobs } from '@/ipc/crewOpsQueries';
import type { CrewProject } from '@/ipc/types';
import { IconButton } from '@/ui/IconButton';
import styles from './MachinesEntry.module.css';
import { MachinesSheet } from './MachinesSheet';

/** The header's way to 機器與作業, counting what is running in the background. */
export function MachinesEntry({ project }: { project: CrewProject }) {
  const { t } = useTranslation();
  const [isOpen, setOpen] = useState(false);
  const jobs = useCrewJobs(project.id);
  const running = jobs.data?.filter((job) => job.state === 'running').length ?? 0;
  return (
    <>
      <IconButton
        label={
          running > 0
            ? t('crewPanels.entry.machinesRunning', { count: running })
            : t('crewPanels.entry.machines')
        }
        icon={
          <span className={styles.icon}>
            <Server />
            {running > 0 && <span className={styles.badge}>{running}</span>}
          </span>
        }
        aria-haspopup="dialog"
        aria-expanded={isOpen}
        className={styles.entry}
        onPress={() => setOpen(true)}
      />
      {isOpen && <MachinesSheet project={project} isOpen onOpenChange={setOpen} />}
    </>
  );
}
