import { useQueryClient } from '@tanstack/react-query';
import { Trash2 } from 'lucide-react';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { applyCrewEvent } from '@/ipc/crewEvents';
import { useDaemon } from '@/ipc/DaemonProvider';
import { toApiError } from '@/ipc/errors';
import { queryKeys } from '@/ipc/queryKeys';
import type { ApiError, CrewProject, CrewTask } from '@/ipc/types';
import { AlertDialog } from '@/ui/AlertDialog';
import { Button } from '@/ui/Button';
import { showToast } from '@/ui/Toast';
import styles from './ProjectSheet.module.css';

/** Deleting the project, asked first, saying what goes and what stays. */
export function DeleteProject({
  project,
  name,
  onDeleted,
}: {
  project: CrewProject;
  name: string;
  onDeleted: () => void;
}) {
  const { t } = useTranslation();
  const daemon = useDaemon();
  const queryClient = useQueryClient();
  const [isAsking, setAsking] = useState(false);
  const [isDeleting, setDeleting] = useState(false);
  const [refusal, setRefusal] = useState<ApiError | null>(null);
  const working =
    queryClient
      .getQueryData<CrewTask[]>(queryKeys.crewOpenTasks(project.id))
      ?.filter((task) => task.state === 'working').length ?? 0;
  const remove = async () => {
    setDeleting(true);
    setRefusal(null);
    try {
      await daemon.call('crew.deleteProject', { project: project.id });
      setAsking(false);
      applyCrewEvent(queryClient, { event: 'crew.projectRemoved', data: { id: project.id } });
      showToast({ title: t('crewLineup.project.deleted', { name }), tone: 'success' });
      onDeleted();
    } catch (error) {
      setRefusal(toApiError(error));
    } finally {
      setDeleting(false);
    }
  };
  return (
    <div className={styles.delete}>
      <Button variant="plain" tone="danger" icon={<Trash2 />} onPress={() => setAsking(true)}>
        {t('crewLineup.project.delete')}
      </Button>
      <AlertDialog
        isOpen={isAsking}
        onOpenChange={(isOpen) => {
          setAsking(isOpen);
          if (!isOpen) setRefusal(null);
        }}
        tone="danger"
        icon={<Trash2 />}
        title={t('crewLineup.project.deleteAsk', { name })}
        isDismissable={!isDeleting}
        actions={(close) => (
          <>
            <Button onPress={close} isDisabled={isDeleting}>
              {t('common.cancel')}
            </Button>
            <Button
              variant="destructive"
              isPending={isDeleting}
              isDisabled={working > 0}
              onPress={() => void remove()}
            >
              {t('crewLineup.project.deleteConfirm')}
            </Button>
          </>
        )}
      >
        <p>
          {working > 0
            ? t('crewLineup.project.deleteBusy', { count: working })
            : t('crewLineup.project.deleteBody')}
        </p>
        {refusal && <ErrorNotice error={refusal} title={t('crewLineup.project.deleteRefused')} />}
      </AlertDialog>
    </div>
  );
}
