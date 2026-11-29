import { useTranslation } from 'react-i18next';
import { ErrorNotice } from '@/features/errors/ErrorNotice';
import type { DesktopStatus } from '@/ipc/desktopApp';
import type { InstanceView } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { StatusDot } from '@/ui/StatusDot';
import styles from './AccountDesktopStatus.module.css';
import { DesktopAppIcon } from './desktopIcon';
import { desktopHasNotice, desktopStatusText } from './desktopText';

/** The account's Claude Desktop while it gets ready; once its windows are up they say it all. */
export function AccountDesktopStatus({ status }: { status: DesktopStatus | null }) {
  const { t } = useTranslation();
  const format = useFormat();
  const text = desktopStatusText(status, t, format.bytes);
  if (!text) return null;
  return (
    <p className={styles.status}>
      <DesktopAppIcon aria-hidden="true" />
      <StatusDot tone="warn" size="small" />
      <span className={styles.label} data-shortens={text.short ? true : undefined}>
        {text.label}
      </span>
      {text.short && <span className={styles.short}>{text.short}</span>}
      {text.amount && (
        <>
          <span className={styles.separator} aria-hidden="true">
            ·
          </span>
          <span className={styles.amount}>{text.amount}</span>
        </>
      )}
    </p>
  );
}

export interface AccountDesktopNoticeProps {
  view: InstanceView;
  status: DesktopStatus | null;
  onRetry: () => void;
}

/** Why Claude Desktop didn't open, with trying again as the first way out. */
export function AccountDesktopNotice({ view, status, onRetry }: AccountDesktopNoticeProps) {
  const { t } = useTranslation();
  if (!desktopHasNotice(status, view)) return null;
  return (
    <ErrorNotice
      error={status.error}
      instanceId={view.instance.id}
      title={t('desktopApp.failedTitle', { name: view.instance.name })}
      extraActions={[{ id: 'retryDesktop', label: t('errorAction.retry'), onPress: onRetry }]}
    />
  );
}
