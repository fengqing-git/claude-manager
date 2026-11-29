import { useTranslation } from 'react-i18next';
import { useTeamJobs } from '@/ipc/queries';
import type { Team } from '@/ipc/types';
import { SlideOver } from '../sheets/SlideOver';
import { TaskDetailView } from './TaskDetailView';

/** A task in a sheet over the page: who does it, its handoff pack and what happened to it. */
export function TaskSheet({
  team,
  job,
  isOpen,
  onClose,
}: {
  team: Team;
  job: string;
  /** Kept false a moment after closing, while the sheet slides away. */
  isOpen: boolean;
  onClose: () => void;
}) {
  const { t } = useTranslation();
  const { data: jobs } = useTeamJobs();
  const title = jobs?.find((one) => one.id === job)?.title ?? '';
  return (
    <SlideOver
      isOpen={isOpen}
      onOpenChange={(open) => !open && onClose()}
      label={t('teams.task.sheetLabel', { title })}
      width={760}
    >
      {(close) => <TaskDetailView team={team} jobId={job} onClose={close} />}
    </SlideOver>
  );
}
