import { CircleCheck, Download } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import type { ComponentState } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { Button } from '@/ui/Button';
import { ProgressBar } from '@/ui/ProgressBar';
import styles from './ComponentCard.module.css';
import { componentProgress, isInstalling } from './componentProgress';
import common from './settings.module.css';

export interface ComponentCardProps {
  name: string;
  component: { state: ComponentState; version: string | null; sizeMib: number | null };
  onInstall?: () => void;
  onCancel?: () => void;
  onRemove?: () => void;
  isBusy?: boolean;
}

/** One downloadable part: what it is, its version and size, and where its download is. */
export function ComponentCard({
  name,
  component,
  onInstall,
  onCancel,
  onRemove,
  isBusy,
}: ComponentCardProps) {
  const { t } = useTranslation();
  const format = useFormat();
  const { state } = component;
  const progress = componentProgress(state, format, t);
  const meta = [
    component.version ? t('settings.components.version', { version: component.version }) : null,
    component.sizeMib !== null ? format.mebibytes(component.sizeMib) : null,
  ].filter(Boolean);
  return (
    <div className={styles.card}>
      <div className={styles.header}>
        <div className={styles.titles}>
          <span className={styles.name}>{name}</span>
          <span className={styles.meta}>
            {meta.length > 0 ? meta.join(' · ') : t('settings.components.notInstalled')}
          </span>
        </div>
        {state.kind === 'installed' ? (
          <span className={styles.end}>
            <span className={styles.installed}>
              <CircleCheck aria-hidden="true" />
              {t('settings.components.installed')}
            </span>
            {onRemove && (
              <Button
                size="small"
                variant="plain"
                className={common.trailing}
                isPending={isBusy}
                onPress={onRemove}
              >
                {t('settings.components.remove')}
              </Button>
            )}
          </span>
        ) : state.kind === 'notInstalled' ? (
          <Button size="small" icon={<Download />} isPending={isBusy} onPress={onInstall}>
            {t('settings.components.download')}
          </Button>
        ) : isInstalling(state) && onCancel ? (
          <Button
            size="small"
            variant="plain"
            className={common.trailing}
            isPending={isBusy}
            onPress={onCancel}
          >
            {t('common.cancel')}
          </Button>
        ) : null}
      </div>
      {progress && (
        <ProgressBar
          aria-label={name}
          value={progress.value}
          isIndeterminate={progress.value === undefined}
          detail={progress.label}
        />
      )}
      {state.kind === 'failed' && <ErrorNotice error={state.error} retry={onInstall} />}
    </div>
  );
}
