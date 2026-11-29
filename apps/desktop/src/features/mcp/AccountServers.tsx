import { useId } from 'react';
import { useTranslation } from 'react-i18next';
import { commandOf } from '@/features/accounts/accountStatus';
import { AccountAvatar } from '@/features/accounts/avatar/AccountAvatar';
import { useAccountStatus } from '@/features/accounts/useAccountStatus';
import type { InstanceView, McpServer } from '@/ipc/types';
import { useListMotion } from '@/lib/motion/useListMotion';
import { ListGroup } from '@/ui/List';
import { StatusDot } from '@/ui/StatusDot';
import styles from './AccountServers.module.css';
import { McpServerRow, type McpServerRowProps } from './McpServerRow';

/**
 * One account's own servers, under the account: who it is and whether it runs, said once for
 * all of them, since a stopped account's servers can't be changed until it starts.
 */
export function AccountServers({
  account,
  servers,
  rowProps,
}: {
  account: InstanceView;
  servers: readonly McpServer[];
  rowProps: Omit<McpServerRowProps, 'server'>;
}) {
  const { t } = useTranslation();
  const heading = useId();
  const status = useAccountStatus(account);
  const { name } = account.instance;
  const isRunning = account.status.state.kind === 'running';
  const motion = useListMotion(servers, (server) => server.id);
  return (
    <section className={styles.group} aria-labelledby={heading}>
      <header className={styles.header}>
        <AccountAvatar instance={account.instance} />
        <h3 id={heading} className={styles.name}>
          {name}
        </h3>
        <span className={styles.command}>{commandOf(account)}</span>
        <span className={styles.state} data-tone={status.tone}>
          <StatusDot tone={status.tone} size="small" />
          {isRunning ? status.label : t('mcp.vm.groupOffline', { state: status.label })}
        </span>
      </header>
      <ListGroup aria-label={t('mcp.vm.groupList', { name })} {...motion.listProps}>
        {motion.entries.map((entry) => (
          <McpServerRow
            key={entry.key}
            server={entry.item}
            {...rowProps}
            motion={motion.rowProps(entry)}
          />
        ))}
      </ListGroup>
    </section>
  );
}
