import { Globe, MemoryStick, ShieldAlert } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { BrowserStatus } from '@/ipc/types';
import { StatusDot } from '@/ui/StatusDot';
import styles from './AccountBrowserStatus.module.css';
import {
  browserHasNotice,
  browserHint,
  browserTone,
  browserWasClosedForMemory,
} from './browserText';

/** The account's browser, once there is something to say: closed is the resting state. */
export function AccountBrowserStatus({ status }: { status: BrowserStatus | null }) {
  const { t } = useTranslation();
  if (!status || status.state === 'stopped') return null;
  return (
    <p className={styles.status} data-tone={browserTone(status)}>
      <Globe aria-hidden="true" />
      <StatusDot tone={browserTone(status)} size="small" />
      <span>{t(status ? `browser.states.${status.state}` : 'browser.unknown')}</span>
    </p>
  );
}

export function AccountBrowserNotice({ status }: { status: BrowserStatus | null }) {
  const { t } = useTranslation();
  if (!browserHasNotice(status)) return null;
  const Icon = browserWasClosedForMemory(status) ? MemoryStick : ShieldAlert;
  return (
    <div className={styles.notice} role="status">
      <Icon aria-hidden="true" />
      <span>{browserHint(status, t)}</span>
    </div>
  );
}
