import { useTranslation } from 'react-i18next';
import { ProxyProtocolTag } from '@/features/proxies/ProxyProtocolTag';
import { isLinkProtocol, proxyAddress } from '@/features/proxies/proxyLink';
import { isFailing, proxyStatusOf } from '@/ipc/proxyChecks';
import { useIsCheckingProxy, useProxy, useProxyReport } from '@/ipc/queries';
import type { InstanceView } from '@/ipc/types';
import { useFormat, useNow } from '@/lib/useFormat';
import { classNames } from '@/ui/classNames';
import styles from './AccountProxyLine.module.css';
import { isAwaitingCompanyProxy, isProxyHidden } from './hiddenProxy';
import { ManagedProxyName } from './ManagedProxy';

/**
 * The proxy's name over where it leads: "日本 · 84 ms" while the account runs, or when the
 * last test happened. The exit place comes from the last test the person ran; while the
 * account runs, its own connections tell whether the proxy works. Until a test, the proxy's
 * address stands in; a proxy the company manages, or its lack of one, says so instead.
 */
export function AccountProxyLine({ view, className }: { view: InstanceView; className?: string }) {
  const { t } = useTranslation();
  const format = useFormat();
  const now = useNow(60_000);
  const listed = useProxy(view.instance.proxyId);
  const report = useProxyReport(view.instance.proxyId);
  const isTesting = useIsCheckingProxy(view.instance.proxyId);
  const isHidden = isProxyHidden(view);
  const proxy = isHidden ? undefined : listed;

  if (!proxy && !isHidden) {
    return (
      <div className={classNames(styles.line, className)}>
        <span className={styles.muted}>{t('proxyHealth.noProxy')}</span>
      </div>
    );
  }
  if (isAwaitingCompanyProxy(view)) {
    return (
      <div className={classNames(styles.line, className)}>
        <ManagedProxyName isMissing className={styles.name} />
        <span className={styles.second}>{t('managedProxy.managedBy')}</span>
      </div>
    );
  }

  const { state, exit } = proxyStatusOf(view, report);
  const failing = isFailing(state);
  const { state: accountState } = view.status;
  const checking =
    isTesting || (accountState.kind === 'starting' && accountState.phase === 'checkingProxy');

  let second: string;
  let tone: 'muted' | 'danger' | 'address' = failing ? 'danger' : 'muted';
  if (failing) second = t(`proxyHealth.${state}`);
  else if (checking) second = t('proxyHealth.checking');
  else if (exit) {
    const place = exit.country ? format.country(exit.country) : isHidden ? null : exit.exitIp;
    const tail =
      accountState.kind === 'running' && exit.latencyMs !== null
        ? format.latency(exit.latencyMs)
        : exit.checkedAt
          ? t('proxyHealth.checkedAgo', { time: format.relative(exit.checkedAt, now) })
          : null;
    second = [place, tail].filter(Boolean).join(' · ');
  } else if (state !== 'unknown') second = t(`proxyHealth.${state}`);
  else if (proxy) {
    second = proxyAddress(proxy.host, proxy.port);
    tone = 'address';
  } else second = t('managedProxy.managedBy');

  return (
    <div
      className={classNames(styles.line, className)}
      title={isHidden ? undefined : (exit?.exitIp ?? undefined)}
    >
      {proxy ? (
        <span className={styles.title}>
          <span className={styles.name}>{proxy.name}</span>
          {isLinkProtocol(proxy.protocol) && <ProxyProtocolTag protocol={proxy.protocol} />}
        </span>
      ) : (
        <ManagedProxyName className={styles.name} />
      )}
      <span className={styles.second} data-tone={tone}>
        {second}
      </span>
    </div>
  );
}
