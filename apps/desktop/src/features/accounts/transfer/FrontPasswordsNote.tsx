import { ShieldAlert } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import { isLinkProxy } from '@/features/proxies/proxyLink';
import { frontsOf } from '@/features/proxies/proxyRoute';
import { useProxies, useProxy } from '@/ipc/queries';
import type { ProxyId } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import styles from './AccountArchiveSheets.module.css';

/**
 * The file takes the proxies gone through first along, secrets included: names those that have
 * any, in the order traffic passes them. Says nothing for an account without them.
 */
export function FrontPasswordsNote({ proxyId }: { proxyId: ProxyId | null | undefined }) {
  const { t } = useTranslation();
  const format = useFormat();
  const proxy = useProxy(proxyId);
  const { data: proxies } = useProxies();
  const fronts = proxy ? frontsOf(proxy, proxies ?? []) : [];
  const names = fronts
    .filter((front) => front.hasCredentials || isLinkProxy(front))
    .map((front) => t('accountTransfer.frontName', { name: front.name }))
    .reverse();
  if (names.length === 0) return null;
  return (
    <p className={styles.warning}>
      <ShieldAlert aria-hidden="true" />
      <span>{t('accountTransfer.frontPasswords', { proxies: format.list(names) })}</span>
    </p>
  );
}
