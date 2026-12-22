import { useQueryClient } from '@tanstack/react-query';
import { RefreshCw } from 'lucide-react';
import { useState } from 'react';
import { Button as AriaButton, DialogTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import { useDialogs } from '@/app/dialogs';
import { cityLabel } from '@/features/accounts/cityNames';
import {
  describeAccountError,
  isAwaitingCompanyProxy,
  isProxyHidden,
} from '@/features/accounts/hiddenProxy';
import { ManagedProxyName, ManagedProxyNote } from '@/features/accounts/ManagedProxy';
import { matchingLocationOverride } from '@/features/accounts/proxyRegion';
import { useErrorToast } from '@/features/errors/useErrorToast';
import { HEALTH_TONES } from '@/features/proxies/ProxyStatus';
import { proxyAddress } from '@/features/proxies/proxyLink';
import { frontsOf, routeText } from '@/features/proxies/proxyRoute';
import { useProxyDetail } from '@/features/proxies/useProxyDetail';
import { currentLanguage } from '@/i18n';
import { useDaemon } from '@/ipc/DaemonProvider';
import { checkProxy, isFailing, proxyStatusOf } from '@/ipc/proxyChecks';
import { useIsCheckingProxy, useProxies, useProxy, useProxyReport } from '@/ipc/queries';
import type { InstanceView } from '@/ipc/types';
import { useFormat, useNow } from '@/lib/useFormat';
import { Button } from '@/ui/Button';
import { Popover } from '@/ui/Popover';
import { StatusDot } from '@/ui/StatusDot';
import styles from './ProxyCapsule.module.css';
import { ProxyRegionDetails } from './ProxyRegionDetails';

type Place = { country: string; countryCode?: string | null; city?: string | null };

/**
 * The account's way out: proxy name and latency, or what is wrong; the addresses and the place
 * only in the details on click. While the account runs, the dot follows how its connections go.
 */
export function ProxyCapsule({ view }: { view: InstanceView }) {
  const { t, i18n } = useTranslation();
  const format = useFormat();
  const dialogs = useDialogs();
  const client = useDaemon();
  const queries = useQueryClient();
  const showError = useErrorToast();
  const { proxyId } = view.instance;
  const listed = useProxy(proxyId);
  const { data: proxies } = useProxies();
  const report = useProxyReport(proxyId);
  const testing = useIsCheckingProxy(proxyId);
  const [isOpen, setOpen] = useState(false);
  // Only the details show the time; a capsule ticking every second re-rendered for nothing.
  const now = useNow(1000, isOpen);
  const instanceId = view.instance.id;
  const isHidden = isProxyHidden(view);
  // The company's proxy has no name or address to show, only how it does.
  const proxy = isHidden ? undefined : listed;
  const detail = useProxyDetail(proxy?.detail);
  const route = proxy ? routeText(frontsOf(proxy, proxies ?? [])) : '';

  if (!proxy && !isHidden) {
    return (
      <AriaButton
        className={styles.capsule}
        data-missing
        onPress={() => dialogs.open({ kind: 'accountSettings', instanceId, section: 'connection' })}
      >
        <StatusDot tone="warn" />
        <span className={styles.name}>{t('proxyHealth.noProxy')}</span>
      </AriaButton>
    );
  }
  if (isAwaitingCompanyProxy(view)) return <AwaitingCompanyProxy view={view} />;

  const name = proxy ? proxy.name : t('managedProxy.name');
  const changeProxy = () => {
    // The settings sheet takes over; the details would otherwise stay on top of it.
    setOpen(false);
    dialogs.open({ kind: 'accountSettings', instanceId, section: 'connection' });
  };
  const { state, exit } = proxyStatusOf(view, report);
  const tone = HEALTH_TONES[state];
  const failing = isFailing(state);
  const exitIp = exit?.exitIp ?? null;
  const correction = matchingLocationOverride(view.instance, exit ? report : undefined);
  const placeLabel = (place: Place | null | undefined) => {
    if (!place) return null;
    const country = place.countryCode ? format.country(place.countryCode) : place.country;
    return [country, place.city ? cityLabel(place.city, i18n.language) : null]
      .filter(Boolean)
      .join(' · ');
  };
  const estimatedLabel =
    placeLabel(exit?.location) ?? (exit?.country ? format.country(exit.country) : null);
  const locationLabel = placeLabel(correction) ?? estimatedLabel;
  const latency =
    exit?.latencyMs != null && view.status.state.kind === 'running'
      ? format.latencyCompact(exit.latencyMs)
      : null;
  const statusText = failing || !latency ? t(`proxyHealth.${state}`) : latency;

  const test = () => {
    if (!proxyId) return;
    checkProxy(client, queries, proxyId).catch((error: unknown) =>
      showError(error, { instanceId }),
    );
  };

  return (
    <DialogTrigger isOpen={isOpen} onOpenChange={setOpen}>
      <AriaButton
        className={styles.capsule}
        aria-label={t('workspace.proxyCapsule', { proxy: name, status: statusText })}
      >
        <StatusDot tone={tone} />
        {proxy ? (
          <span className={styles.name}>{name}</span>
        ) : (
          <ManagedProxyName className={styles.name} />
        )}
        {failing ? (
          <span className={styles.problem}>{t(`proxyHealth.${state}`)}</span>
        ) : (
          latency && <span className={styles.latency}>{latency}</span>
        )}
      </AriaButton>
      <Popover
        placement="bottom end"
        aria-label={t('workspace.proxyDetails')}
        className={styles.popover}
      >
        <div className={styles.details}>
          <header className={styles.heading}>
            <h2>{name}</h2>
            <span className={styles.state} data-tone={testing ? 'off' : tone}>
              <StatusDot tone={testing ? 'off' : tone} />
              {testing ? t('proxyHealth.checking') : t(`proxyHealth.${state}`)}
            </span>
          </header>
          <dl className={styles.facts}>
            {proxy && (
              <>
                <dt>{t('workspace.proxyAddress')}</dt>
                <dd className="mono selectable">{proxyAddress(proxy.host, proxy.port)}</dd>
                <dt>{t('workspace.proxyProtocol')}</dt>
                <dd>
                  {[t(`proxies.protocols.${proxy.protocol}`), detail].filter(Boolean).join(' · ')}
                </dd>
                {route && (
                  <>
                    <dt>{t('proxies.front')}</dt>
                    <dd title={route}>{route}</dd>
                  </>
                )}
              </>
            )}
            {/* A company proxy's exit address is most often its own: only where it is shows. */}
            {!isHidden && (
              <>
                <dt>{t('workspace.exitIp')}</dt>
                <dd className="mono selectable">{exitIp ?? '—'}</dd>
              </>
            )}
            <dt>{t('workspace.location')}</dt>
            <dd title={locationLabel ?? undefined}>{locationLabel ?? '—'}</dd>
            <dt>{t('workspace.latency')}</dt>
            <dd className="tabular">
              {exit?.latencyMs != null ? format.latency(exit.latencyMs) : '—'}
            </dd>
            <dt>{t('workspace.lastChecked')}</dt>
            <dd>
              {report?.checkedAt
                ? format.relative(report.checkedAt, now)
                : t('workspace.neverChecked')}
            </dd>
          </dl>
          {report?.error && isFailing(report.state) && (
            <p className={styles.error}>
              {describeAccountError(report.error, view, currentLanguage()).hint}
            </p>
          )}
          <div className={styles.actions}>
            <Button size="small" icon={<RefreshCw />} isPending={testing} onPress={test}>
              {report ? t('workspace.testAgain') : t('proxies.editor.test')}
            </Button>
            {proxy && (
              <Button size="small" onPress={changeProxy}>
                {t('workspace.changeProxy')}
              </Button>
            )}
          </div>
          {isHidden && <ManagedProxyNote view={view} />}
          <ProxyRegionDetails
            view={view}
            report={exit ? report : undefined}
            estimatedLabel={estimatedLabel}
            correctionLabel={correction ? placeLabel(correction) : null}
            now={now}
          />
        </div>
      </Popover>
    </DialogTrigger>
  );
}

/** No proxy yet, and none to pick: the company sets it. Pressed, it says so. */
function AwaitingCompanyProxy({ view }: { view: InstanceView }) {
  const { t } = useTranslation();
  return (
    <DialogTrigger>
      <AriaButton className={styles.capsule} aria-label={t('managedProxy.noProxyLabel')}>
        <StatusDot tone="off" />
        <ManagedProxyName isMissing className={styles.name} />
      </AriaButton>
      <Popover
        placement="bottom end"
        aria-label={t('workspace.proxyDetails')}
        className={styles.popover}
      >
        <div className={styles.details}>
          <header className={styles.heading}>
            <h2>{t('proxyHealth.noProxy')}</h2>
          </header>
          <ManagedProxyNote view={view} />
        </div>
      </Popover>
    </DialogTrigger>
  );
}
