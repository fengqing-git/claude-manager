import { Link } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { AccountAvatar } from '@/features/accounts/avatar/AccountAvatar';
import type { InstanceView } from '@/ipc/types';
import { classNames } from '@/ui/classNames';
import { Tooltip } from '@/ui/Tooltip';
import styles from './ProxyUsers.module.css';

/** More accounts than this show as avatars alone, so the cell keeps to one line. */
const NAMED = 2;

/** The accounts using a proxy, each a link to its workspace. */
export function ProxyUsers({
  proxyName,
  users,
  className,
}: {
  proxyName: string;
  users: readonly InstanceView[];
  className?: string;
}) {
  const { t } = useTranslation();
  if (users.length === 0) {
    return <p className={classNames(styles.none, className)}>{t('proxies.noAccounts')}</p>;
  }
  const named = users.length <= NAMED;
  return (
    <ul
      className={classNames(styles.users, className)}
      aria-label={t('proxies.usedBy', { name: proxyName })}
    >
      {users.map(({ instance }) => (
        <li key={instance.id}>
          <Tooltip content={instance.name} isDisabled={named}>
            <Link
              href={`/accounts/${instance.slot}`}
              className={styles.user}
              data-named={named || undefined}
              aria-label={named ? undefined : instance.name}
            >
              <AccountAvatar instance={instance} />
              {named && <span className={styles.name}>{instance.name}</span>}
            </Link>
          </Tooltip>
        </li>
      ))}
    </ul>
  );
}
