import { ShieldAlert, ShieldQuestion } from 'lucide-react';
import { useEffect, useId, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { useHost } from '@/ipc/DaemonProvider';
import type { SshHostKey, SshPresentedHostKey } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { CopyButton } from '@/ui/CopyButton';
import { classNames } from '@/ui/classNames';
import styles from './HostKeyCard.module.css';
import { algorithmLabel } from './sshServer';

export interface HostKeyCardProps {
  presented: SshPresentedHostKey;
  /** The key trusted before, for a changed one. */
  previous?: SshHostKey | null;
  isPending?: boolean;
  onTrust: () => void;
  onCancel: () => void;
  className?: string;
}

function Fingerprint({ hostKey, label }: { hostKey: SshHostKey; label: string }) {
  const { t } = useTranslation();
  const host = useHost();
  return (
    <div className={styles.fingerprint}>
      <span className={styles.fingerprintLabel}>{label}</span>
      <span className={styles.algorithm}>{algorithmLabel(hostKey.algorithm)}</span>
      <code className={classNames(styles.value, 'selectable')}>{hostKey.fingerprint}</code>
      <CopyButton
        size="small"
        label={t('sshServers.hostKey.copyFingerprint')}
        className={styles.copy}
        onCopy={() => host.copyText(hostKey.fingerprint)}
      />
    </div>
  );
}

/**
 * The server's identity, before anything signs in: its fingerprint to compare and a plain
 * question. A changed key is a red warning that takes a second, deliberate press to accept.
 */
export function HostKeyCard({
  presented,
  previous,
  isPending,
  onTrust,
  onCancel,
  className,
}: HostKeyCardProps) {
  const { t } = useTranslation();
  const titleId = useId();
  const card = useRef<HTMLElement>(null);
  const [isConfirming, setConfirming] = useState(false);
  const changed = presented.status === 'changed';

  // Said at once and reachable from the keyboard: the next step is the person's decision.
  useEffect(() => {
    card.current?.focus({ preventScroll: false });
  }, []);

  return (
    <section
      ref={card}
      className={classNames(styles.card, className)}
      data-tone={changed ? 'danger' : 'neutral'}
      aria-labelledby={titleId}
      tabIndex={-1}
    >
      <span className={styles.icon} aria-hidden="true">
        {changed ? <ShieldAlert /> : <ShieldQuestion />}
      </span>
      <div className={styles.body}>
        <p id={titleId} className={styles.title}>
          {t(changed ? 'sshServers.hostKey.changedTitle' : 'sshServers.hostKey.newTitle')}
        </p>
        <p className={styles.text}>
          {t(changed ? 'sshServers.hostKey.changedBody' : 'sshServers.hostKey.newBody')}
        </p>
        <div className={styles.fingerprints}>
          {changed && previous && (
            <Fingerprint hostKey={previous} label={t('sshServers.hostKey.previous')} />
          )}
          <Fingerprint
            hostKey={presented}
            label={t(changed ? 'sshServers.hostKey.current' : 'sshServers.hostKey.fingerprint')}
          />
        </div>
        {changed && isConfirming && (
          <p className={styles.confirm} role="status">
            {t('sshServers.hostKey.confirmChanged')}
          </p>
        )}
        <div className={styles.actions}>
          <Button size="small" onPress={onCancel}>
            {t('common.cancel')}
          </Button>
          {!changed && (
            <Button size="small" variant="primary" isPending={isPending} onPress={onTrust}>
              {t('sshServers.hostKey.trust')}
            </Button>
          )}
          {changed && !isConfirming && (
            <Button size="small" tone="danger" variant="plain" onPress={() => setConfirming(true)}>
              {t('sshServers.hostKey.trustChanged')}
            </Button>
          )}
          {changed && isConfirming && (
            <Button
              size="small"
              variant="destructive"
              isPending={isPending}
              onPress={onTrust}
              autoFocus
            >
              {t('sshServers.hostKey.confirmTrust')}
            </Button>
          )}
        </div>
      </div>
    </section>
  );
}
