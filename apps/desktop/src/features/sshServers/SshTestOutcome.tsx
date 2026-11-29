import { CircleCheck, KeyRound } from 'lucide-react';
import type { ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import { currentLanguage } from '@/i18n';
import { describeError } from '@/i18n/errorText';
import type { SshTestResult } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { classNames } from '@/ui/classNames';
import { InlineError } from '@/ui/InlineError';
import styles from './SshTestOutcome.module.css';
import { softwareOf } from './sshServer';

/** 「已連線 · Linux 6.8.0 x86_64 · OpenSSH 9.6 · 38 毫秒」 */
export function useConnectedText() {
  const { t } = useTranslation();
  const format = useFormat();
  return (result: SshTestResult) =>
    [
      t('sshServers.result.connected'),
      result.system,
      softwareOf(result.serverVersion),
      result.latencyMs === null ? null : format.latency(result.latencyMs),
    ]
      .filter(Boolean)
      .join(' · ');
}

export interface SshTestOutcomeProps {
  result: SshTestResult;
  /** A generated key not on the server yet: signing in fails, and that is expected. */
  isKeyNotInstalled?: boolean;
  /** Buttons that fix a failure, such as 「編輯…」. */
  actions?: ReactNode;
  className?: string;
}

/** How a test went, once the host key question is settled: connected, or why not. */
export function SshTestOutcome({
  result,
  isKeyNotInstalled,
  actions,
  className,
}: SshTestOutcomeProps) {
  const { t } = useTranslation();
  const connected = useConnectedText();
  if (result.isOk) {
    return (
      <p className={classNames(styles.ok, className)} role="status">
        <CircleCheck aria-hidden="true" />
        <span>{connected(result)}</span>
      </p>
    );
  }
  if (isKeyNotInstalled && result.error?.code === 'ssh_auth_failed') {
    return (
      <p className={classNames(styles.note, className)} role="status">
        <KeyRound aria-hidden="true" />
        <span>{t('sshServers.result.keyNotInstalled')}</span>
      </p>
    );
  }
  if (!result.error) return null;
  const text = describeError(result.error, currentLanguage());
  return (
    <InlineError
      className={className}
      title={text.title}
      hint={text.hint}
      details={{ code: result.error.code, message: result.error.message }}
      actions={actions}
    />
  );
}
