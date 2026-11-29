import { Building2 } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import type { InstanceView } from '@/ipc/types';
import { classNames } from '@/ui/classNames';
import styles from './ManagedProxy.module.css';

/**
 * Where a proxy's name would be, for one the company manages: a small building, then
 * 「公司代理伺服器」, or 「沒有代理伺服器」 until the company sets one. Its real name and
 * address are never shown.
 */
export function ManagedProxyName({
  isMissing = false,
  className,
}: {
  isMissing?: boolean;
  className?: string;
}) {
  const { t } = useTranslation();
  return (
    <span className={classNames(styles.name, className)}>
      <Building2 aria-hidden="true" className={styles.icon} />
      <span className={styles.text}>
        {isMissing ? t('proxyHealth.noProxy') : t('managedProxy.name')}
      </span>
    </span>
  );
}

/**
 * Why there is nothing to change: the company manages the proxy, and the administrator
 * changes it. An account on the company's monitoring list may also get a new one remotely.
 */
export function ManagedProxyNote({
  view,
  className,
}: {
  view: Pick<InstanceView, 'managed'>;
  className?: string;
}) {
  const { t } = useTranslation();
  return (
    <p className={classNames(styles.note, className)}>
      <Building2 aria-hidden="true" className={styles.noteIcon} />
      <span className={styles.noteText}>
        <span className={styles.notePart}>{t('managedProxy.note')}</span>
        {view.managed && <span className={styles.notePart}>{t('managedProxy.remote')}</span>}
      </span>
    </p>
  );
}
