import { useNavigate } from '@tanstack/react-router';
import { CircleCheck, Download } from 'lucide-react';
import { useEffect, useRef } from 'react';
import { useTranslation } from 'react-i18next';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import { useDaemon } from '@/ipc/DaemonProvider';
import { useComponents } from '@/ipc/queries';
import { useFormat } from '@/lib/useFormat';
import { Button } from '@/ui/Button';
import { ProgressBar } from '@/ui/ProgressBar';
import { componentProgress } from '../../settings/sections/componentProgress';
import { StepLayout } from '../StepLayout';
import type { useOnboardingFlow } from '../useOnboardingFlow';
import styles from './steps.module.css';

/**
 * The last step: the Linux image starts downloading on arrival, and the person can start using
 * the app right away while it finishes in the background.
 */
export function LinuxStep({ flow }: { flow: ReturnType<typeof useOnboardingFlow> }) {
  const { t } = useTranslation();
  const format = useFormat();
  const client = useDaemon();
  const navigate = useNavigate();
  const { data: components } = useComponents();
  const linux = components?.find((component) => component.id === 'linux');
  const started = useRef(false);

  useEffect(() => {
    if (!linux || started.current) return;
    if (linux.state.kind === 'notInstalled') {
      started.current = true;
      void client.call('components.install', { id: 'linux' }).catch(() => {
        // The component's failed state carries the error; nothing else to do here.
      });
    }
  }, [linux, client]);

  const state = linux?.state;
  const progress = state ? componentProgress(state, format, t) : null;
  return (
    <StepLayout
      icon={<Download />}
      title={t('onboarding.linux.title')}
      subtitle={t('onboarding.linux.subtitle')}
      secondary={
        <Button variant="plain" onPress={flow.back}>
          {t('onboarding.back')}
        </Button>
      }
      primary={
        <Button
          variant="primary"
          isPending={flow.isFinishing}
          onPress={() => flow.finish(() => void navigate({ to: '/accounts' }))}
        >
          {t('onboarding.linux.finish')}
        </Button>
      }
    >
      {state?.kind === 'installed' ? (
        <div className={styles.well}>
          <span className={styles.ok} aria-hidden="true">
            <CircleCheck />
          </span>
          <span className={styles.wellTitle}>{t('onboarding.linux.ready')}</span>
          {typeof linux?.sizeMib === 'number' && (
            <span className={styles.wellMeta}>{format.mebibytes(linux.sizeMib)}</span>
          )}
        </div>
      ) : state?.kind === 'failed' ? (
        <ErrorNotice
          error={state.error}
          retry={() => void client.call('components.install', { id: 'linux' })}
        />
      ) : (
        <div className={styles.well}>
          <ProgressBar
            className={styles.progress}
            label={progress?.label ?? t('settings.components.resolving')}
            value={progress?.value}
            isIndeterminate={progress?.value === undefined}
          />
        </div>
      )}
    </StepLayout>
  );
}
