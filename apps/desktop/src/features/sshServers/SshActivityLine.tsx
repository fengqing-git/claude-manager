import { useQueryClient } from '@tanstack/react-query';
import { ArrowRightLeft } from 'lucide-react';
import { Fragment, type ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { useDaemonMutation } from '@/ipc/mutations';
import { queryKeys } from '@/ipc/queryKeys';
import type { InstanceView, SshForward, SshServerActivity } from '@/ipc/types';
import { Button } from '@/ui/Button';
import { classNames } from '@/ui/classNames';
import { showToast } from '@/ui/Toast';
import styles from './SshActivityLine.module.css';

/** Whether there is anything to say about what the server is doing. */
export function hasActivity(
  activity: SshServerActivity | undefined,
): activity is SshServerActivity {
  return Boolean(
    activity &&
      (activity.jobs > 0 ||
        activity.transfers > 0 ||
        activity.terminals > 0 ||
        activity.forwards.length > 0),
  );
}

function ForwardItem({ forward, account }: { forward: SshForward; account: string }) {
  const { t } = useTranslation();
  const queryClient = useQueryClient();
  const showError = useErrorToast();
  const port = String(forward.guestPort);
  const close = useDaemonMutation('sshServer.closeForward', {
    onSuccess: () => {
      queryClient.setQueryData<SshServerActivity[]>(queryKeys.sshActivity, (list) =>
        list?.map((entry) => ({
          ...entry,
          forwards: entry.forwards.filter((other) => other.id !== forward.id),
        })),
      );
      showToast({ title: t('sshServers.activity.forwardClosed', { port }), tone: 'success' });
    },
    onError: (error) => showError(error),
  });
  return (
    <span className={styles.forward}>
      <ArrowRightLeft aria-hidden="true" />
      <span className={styles.forwardText}>
        {t('sshServers.activity.forward', { port, target: forward.target, account })}
      </span>
      <Button
        size="small"
        variant="plain"
        className={styles.close}
        isPending={close.isPending}
        aria-label={t('sshServers.activity.closeForwardName', { port })}
        onPress={() => close.mutate({ id: forward.id })}
      >
        {t('sshServers.activity.closeForward')}
      </Button>
    </span>
  );
}

/**
 * What a server is doing now, under its row: 「2 個背景工作 · 1 個傳輸 · 轉發 5432 →
 * 127.0.0.1:5432（Work）［關閉］」. Forwards can be closed from here.
 */
export function SshActivityLine({
  activity,
  accounts,
  className,
}: {
  activity: SshServerActivity;
  accounts: readonly InstanceView[];
  className?: string;
}) {
  const { t } = useTranslation();
  const items: { key: string; node: ReactNode }[] = [];
  if (activity.jobs > 0) {
    items.push({ key: 'jobs', node: t('sshServers.activity.jobs', { count: activity.jobs }) });
  }
  if (activity.transfers > 0) {
    items.push({
      key: 'transfers',
      node: t('sshServers.activity.transfers', { count: activity.transfers }),
    });
  }
  if (activity.terminals > 0) {
    items.push({
      key: 'terminals',
      node: t('sshServers.activity.terminals', { count: activity.terminals }),
    });
  }
  for (const forward of activity.forwards) {
    const account =
      accounts.find((view) => view.instance.id === forward.instance)?.instance.name ?? '—';
    items.push({
      key: forward.id,
      node: <ForwardItem forward={forward} account={account} />,
    });
  }
  return (
    <div className={classNames(styles.line, className)}>
      {items.map((item, index) => (
        <Fragment key={item.key}>
          {index > 0 && (
            <span className={styles.separator} aria-hidden="true">
              ·
            </span>
          )}
          <span className={styles.item}>{item.node}</span>
        </Fragment>
      ))}
    </div>
  );
}
