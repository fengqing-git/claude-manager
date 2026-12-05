import { Square } from 'lucide-react';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { useStopCrewJob } from '@/ipc/crewOpsMutations';
import { toApiError } from '@/ipc/errors';
import type { ApiError, CrewJob } from '@/ipc/types';
import { AlertDialog } from '@/ui/AlertDialog';
import { Button } from '@/ui/Button';
import styles from './Jobs.module.css';

/** Stopping ends the command and what it started, so it is asked first. */
export function StopJob({ job, onClose }: { job: CrewJob; onClose: () => void }) {
  const { t } = useTranslation();
  const stop = useStopCrewJob();
  const [refusal, setRefusal] = useState<ApiError | null>(null);
  return (
    <AlertDialog
      isOpen
      onOpenChange={(isOpen) => {
        if (!isOpen) onClose();
      }}
      tone="danger"
      icon={<Square />}
      title={t('crewPanels.jobs.stopAsk')}
      isDismissable={!stop.isPending}
      actions={(close) => (
        <>
          <Button autoFocus onPress={close} isDisabled={stop.isPending}>
            {t('common.cancel')}
          </Button>
          <Button
            variant="destructive"
            isPending={stop.isPending}
            onPress={() => {
              setRefusal(null);
              stop.mutate(
                { project: job.project, job: job.id },
                { onSuccess: onClose, onError: (error) => setRefusal(toApiError(error)) },
              );
            }}
          >
            {t('crewPanels.jobs.stop')}
          </Button>
        </>
      )}
    >
      <p className={styles.stopCommand}>
        <code>{job.command}</code>
      </p>
      <p>{t('crewPanels.jobs.stopBody')}</p>
      {refusal && <ErrorNotice error={refusal} title={t('crewPanels.jobs.stopRefused')} />}
    </AlertDialog>
  );
}
