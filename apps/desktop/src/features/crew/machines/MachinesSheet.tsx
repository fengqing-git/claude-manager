import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useCrewMachines } from '@/ipc/crewOpsQueries';
import type { CrewMachines, CrewProject } from '@/ipc/types';
import { useNow } from '@/lib/useFormat';
import { type ModalProps, Sheet } from '@/ui/Sheet';
import { Spinner } from '@/ui/Spinner';
import { JobList } from '../jobs/JobList';
import { useShownProject } from '../lineup/edits/overlays';
import { MachineCommandSheet } from '../project/workflow/MachineCommandSheet';
import { LoadProblem } from '../ui/LoadProblem';
import { useCrewNav } from '../useCrewNav';
import { BuildSlots } from './BuildSlots';
import { ChatSeats } from './ChatSeats';
import { Disks } from './Disks';
import styles from './Machines.module.css';
import { OtherMachines } from './OtherMachines';
import { useTaskNames } from './useTaskNames';

function tasksIn(data: CrewMachines): (string | undefined)[] {
  const slots = [...data.buildSlots.running, ...data.buildSlots.queued];
  const entries = data.machines.flatMap((machine) => [...machine.running, ...machine.queued]);
  return [...slots, ...entries].map((each) => each.task);
}

/**
 * 機器與作業: who holds this computer's build slots and other machines, how many members'
 * conversations are open, and what still runs.
 */
export function MachinesSheet({ project: given, ...props }: ModalProps & { project: CrewProject }) {
  const { t } = useTranslation();
  const project = useShownProject(given);
  const go = useCrewNav();
  const now = useNow(10_000);
  const query = useCrewMachines(project.id);
  const nameOf = useTaskNames(project.id, query.data ? tasksIn(query.data) : []);
  const [isEditing, setEditing] = useState(false);
  const open = (goal: string, task?: string) => {
    props.onOpenChange(false);
    go({ tab: 'chat', goal, task });
  };
  return (
    <Sheet {...props} size="medium" title={t('crewPanels.machines.title')}>
      <div className={styles.page}>
        {query.error && !query.data ? (
          <LoadProblem
            error={query.error}
            title={t('crewPanels.machines.unread')}
            onRetry={() => void query.refetch()}
            isCompact
          />
        ) : !query.data ? (
          <div className={styles.loading}>
            <Spinner label={t('common.loading')} />
          </div>
        ) : (
          <>
            <BuildSlots slots={query.data.buildSlots} now={now} nameOf={nameOf} onOpen={open} />
            {query.data.chats && <ChatSeats seats={query.data.chats} />}
            <OtherMachines
              data={query.data}
              now={now}
              nameOf={nameOf}
              onOpen={open}
              onEdit={() => setEditing(true)}
            />
            <Disks data={query.data} />
          </>
        )}
        <JobList project={project.id} onOpen={open} />
      </div>
      {isEditing && <MachineCommandSheet project={project} isOpen onOpenChange={setEditing} />}
    </Sheet>
  );
}
