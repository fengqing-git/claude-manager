import { CircleArrowUp } from 'lucide-react';
import { useEffect } from 'react';
import { useTranslation } from 'react-i18next';
import { useDialogs } from '@/app/dialogs';
import { requestQuit } from '@/app/QuitDialog';
import { GateWindow } from '@/features/auth/GateWindow';
import { StepLayout } from '@/features/onboarding/StepLayout';
import type { UpdateStatus } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { ReleasesPageButton } from './ReleasesPageButton';
import styles from './RequiredUpdateScreen.module.css';
import { UpdateAction } from './UpdateAction';
import { UpdateDetails, useReleaseMeta } from './UpdateDetails';
import { useAppUpdate } from './useAppUpdate';

/**
 * This version is below the server's minimum: nothing else works until it is updated, so the
 * whole window offers the update. Quitting stays possible.
 */
export function RequiredUpdateScreen({ status }: { status: UpdateStatus }) {
  const { t } = useTranslation();
  const dialogs = useDialogs();
  const update = useAppUpdate();
  const meta = useReleaseMeta(update);
  const { latest } = update;

  // Nothing opened over the app stays open over this screen.
  useEffect(() => dialogs.close(), [dialogs]);

  return (
    <GateWindow>
      <StepLayout
        icon={<CircleArrowUp />}
        title={t('appUpdate.requiredTitle')}
        subtitle={
          status.minimumVersion
            ? t('appUpdate.requiredDetail', {
                current: status.current,
                minimum: status.minimumVersion,
              })
            : undefined
        }
        secondary={
          <Button variant="plain" onPress={requestQuit}>
            {t('appUpdate.quit')}
          </Button>
        }
        primary={
          latest ? (
            <UpdateAction update={update} />
          ) : (
            <Button variant="primary" isPending={update.isChecking} onPress={update.check}>
              {t('appUpdate.check')}
            </Button>
          )
        }
      >
        {latest ? (
          <>
            <p className={styles.release}>
              <span className={styles.version}>
                {t('appUpdate.title', { version: latest.version })}
              </span>
              {meta && <span className={styles.meta}>{meta}</span>}
            </p>
            <UpdateDetails update={update} />
          </>
        ) : (
          <div className={styles.noRelease}>
            <p className={styles.waiting} role="status">
              {update.checkFailure
                ? t('appUpdate.requiredCheckFailed')
                : t('appUpdate.requiredNoRelease')}
            </p>
            {/* Getting it by hand always works, even while checking doesn't. */}
            <ReleasesPageButton />
          </div>
        )}
      </StepLayout>
    </GateWindow>
  );
}
