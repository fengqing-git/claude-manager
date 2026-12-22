import { Link } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { AccountAvatar } from '@/features/accounts/avatar/AccountAvatar';
import type { InstanceView, ProxyServer } from '@/ipc/types';
import { joinedCjk } from '@/lib/format';
import { useFormat } from '@/lib/useFormat';
import { classNames } from '@/ui/classNames';
import { Tooltip } from '@/ui/Tooltip';
import styles from './ProxyUsers.module.css';

/** More accounts than this show as avatars alone, more proxies as a count: one line at most. */
const NAMED = 2;

/**
 * The accounts using a proxy, each a link to its workspace. Without any, the proxies that go
 * through it, so one that others need never reads as unused.
 */
export function ProxyUsers({
  proxyName,
  users,
  passers,
  className,
}: {
  proxyName: string;
  users: readonly InstanceView[];
  /** The proxies that go through this one directly. */
  passers: readonly ProxyServer[];
  className?: string;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  if (users.length === 0) {
    const names = format.list(passers.map((proxy) => proxy.name));
    let text: string = t('proxies.noAccounts');
    if (passers.length > NAMED) text = t('proxies.passedByCount', { count: passers.length });
    else if (passers.length > 0) text = joinedCjk(t('proxies.passedBy', { proxies: names }));
    return <p className={classNames(styles.none, className)}>{text}</p>;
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
