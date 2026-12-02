import { useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useDialogs } from '@/app/dialogs';
import type { UpdateOutcome } from '@/ipc/client';
import { useHost } from '@/ipc/DaemonProvider';
import { Banner } from '@/ui/Banner';
import { Button } from '@/ui/Button';
import { ReleasesPageButton } from './ReleasesPageButton';
import styles from './UpdateOutcomeBanner.module.css';
import { useAppUpdate } from './useAppUpdate';

/** Where the setup program stopped, as `appUpdate.outcome.stage.*` says it. */
const STAGES = {
  app_running: 'appRunning',
  vc_runtime: 'vcRuntime',
  folder: 'folder',
  verify: 'verify',
  in_use: 'inUse',
  stop_service: 'stopService',
  files: 'files',
  swap: 'swap',
  runtime: 'runtime',
  webview2: 'webview2',
  timeout: 'timeout',
  interrupted: 'interrupted',
  patch: 'patch',
} as const;

function stageKey(stage: string) {
  const name = Object.hasOwn(STAGES, stage) ? STAGES[stage as keyof typeof STAGES] : 'other';
  return `appUpdate.outcome.stage.${name}` as const;
}

/**
 * After an update on Windows, once: 「已更新到 0.2.0」, or why it didn't finish and whether the
 * previous version is untouched, with the way to try again while the update is still offered.
 */
export function UpdateOutcomeBanner({ className }: { className?: string }) {
  const { t } = useTranslation();
  const host = useHost();
  const dialogs = useDialogs();
  const { latest } = useAppUpdate();
  const [outcome, setOutcome] = useState<UpdateOutcome | null>(null);

  useEffect(() => {
    let isCurrent = true;
    host.updateOutcome().then(
      (told) => {
        if (isCurrent) setOutcome(told);
      },
      () => {},
    );
    return () => {
      isCurrent = false;
    };
  }, [host]);

  if (!outcome) return null;
  const dismiss = () => setOutcome(null);
  if (outcome.kind === 'updated') {
    return (
      <Banner tone="info" className={className} onDismiss={dismiss}>
        {t('appUpdate.outcome.updated', { version: outcome.version })}
      </Banner>
    );
  }
  const reason = t(stageKey(outcome.stage), { detail: outcome.detail });
  // The installed files failed their check: only a fresh installer from the downloads page helps.
  const isBroken = outcome.stage === 'verify';
  return (
    <Banner
      tone="warn"
      className={className}
      onDismiss={dismiss}
      actions={
        isBroken ? (
          <ReleasesPageButton />
        ) : (
          latest && (
            <Button size="small" onPress={() => dialogs.open({ kind: 'update' })}>
              {t('appUpdate.open')}
            </Button>
          )
        )
      }
    >
      <span className={styles.title}>
        {t('appUpdate.outcome.failed', { version: outcome.version })}
      </span>
      <span className={styles.body}>
        {outcome.changed ? reason : t('appUpdate.outcome.unchanged', { reason })}
      </span>
    </Banner>
  );
}
