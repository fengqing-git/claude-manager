import { FolderOpen } from 'lucide-react';
import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { useHost } from '@/ipc/DaemonProvider';
import type { DevStatus } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { SettingsGroup, SettingsRow } from '@/ui/SettingsGroup';
import { BuildFailure } from './BuildFailure';
import { BuildProgress } from './BuildProgress';
import styles from './DeveloperSettings.module.css';
import { useDevCancel, useDismissedBuild } from './useDevActions';
import { useStartBuild } from './useStartBuild';

/**
 * 「從資料夾載入」: the system's folder picker, then the build in view. A first build that
 * failed stays here with why until it is put away or another build starts; a plugin loaded
 * before shows its own builds in its row.
 */
export function LoadGroup({ status }: { status: DevStatus }) {
  const { t } = useTranslation();
  const host = useHost();
  const build = useStartBuild();
  const cancel = useDevCancel();
  const showError = useErrorToast();
  const { dismissed, dismiss } = useDismissedBuild();
  const [isPicking, setPicking] = useState(false);
  const current = status.build;
  const isRunning = current?.state === 'running';
  const firstLoad = current?.plugin === null ? current : null;

  const choose = async () => {
    setPicking(true);
    try {
      const folder = await host.pickFolder();
      if (folder) build.start(folder);
    } finally {
      setPicking(false);
    }
  };

  return (
    <SettingsGroup>
      <SettingsRow label={t('developer.load.label')} description={t('developer.load.description')}>
        <Button
          size="small"
          icon={<FolderOpen />}
          isDisabled={isRunning || build.isPending || isPicking}
          onPress={() => void choose()}
        >
          {t('developer.load.choose')}
        </Button>
      </SettingsRow>
      {firstLoad?.state === 'running' && (
        <SettingsRow className={styles.buildRow}>
          <BuildProgress
            build={firstLoad}
            isCancelling={cancel.isPending}
            onCancel={() => cancel.mutate(undefined, { onError: (error) => showError(error) })}
          />
        </SettingsRow>
      )}
      {firstLoad?.state === 'failed' && dismissed !== firstLoad.id && (
        <SettingsRow className={styles.buildRow}>
          <BuildFailure
            build={firstLoad}
            isRetrying={build.isPending}
            onRetry={() => build.start(firstLoad.folder)}
            onDismiss={() => dismiss(firstLoad.id)}
          />
        </SettingsRow>
      )}
    </SettingsGroup>
  );
}
