import { useEffect, useRef, useState } from 'react';
import { Link } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { AccountAvatar } from '@/features/accounts/avatar/AccountAvatar';
import type { InstanceView } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { classNames } from '@/ui/classNames';
import { Tooltip } from '@/ui/Tooltip';
import styles from './SshAccessFaces.module.css';

/** More accounts than this show as faces alone, so the cell keeps to one line. */
const NAMED = 2;
const SHOWN = 4;
/** Narrower than this, two named accounts show their faces alone (the stylesheet's own limit). */
const FACES_ONLY_BELOW = 180;

/** Whether the cell is too narrow for its names, so they move into tooltips. */
function useIsTight(isWatched: boolean) {
  const list = useRef<HTMLUListElement>(null);
  const [isTight, setTight] = useState(false);
  useEffect(() => {
    const element = list.current;
    if (!isWatched || !element || typeof ResizeObserver === 'undefined') return;
    const observer = new ResizeObserver(([entry]) => {
      if (entry) setTight(entry.contentRect.width < FACES_ONLY_BELOW);
    });
    observer.observe(element);
    return () => observer.disconnect();
  }, [isWatched]);
  return { list, isTight: isWatched && isTight };
}

/** The accounts whose Claude may use a server, each a way to its workspace. */
export function SshAccessFaces({
  accounts,
  className,
}: {
  accounts: readonly InstanceView[];
  className?: string;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  const { list, isTight } = useIsTight(accounts.length === NAMED);
  if (accounts.length === 0) {
    return <p className={classNames(styles.none, className)}>{t('sshServers.noAccounts')}</p>;
  }
  const named = accounts.length <= NAMED;
  const shown = named ? accounts : accounts.slice(0, SHOWN);
  const hidden = accounts.slice(shown.length);
  return (
    <ul
      ref={list}
      className={classNames(styles.faces, className)}
      data-named={named || undefined}
      aria-label={t('sshServers.accessSummary', {
        accounts: format.list(accounts.map((view) => view.instance.name)),
      })}
    >
      {shown.map(({ instance }) => (
        <li key={instance.id}>
          <Tooltip content={instance.name} isDisabled={named && !isTight}>
            <Link
              href={`/accounts/${instance.slot}`}
              className={styles.face}
              data-named={named || undefined}
              aria-label={instance.name}
            >
              <AccountAvatar instance={instance} />
              {named && <span className={styles.name}>{instance.name}</span>}
            </Link>
          </Tooltip>
        </li>
      ))}
      {hidden.length > 0 && (
        <li className={styles.more} title={format.list(hidden.map((view) => view.instance.name))}>
          +{hidden.length}
        </li>
      )}
    </ul>
  );
}
