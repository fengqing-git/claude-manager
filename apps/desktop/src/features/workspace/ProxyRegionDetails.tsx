import { useTranslation } from 'react-i18next';
import { isProxyHidden } from '@/features/accounts/hiddenProxy';
import { awaitsTimezone, localeParts } from '@/features/accounts/proxyRegion';
import { EnvironmentSettings } from '@/features/accounts/settings/EnvironmentSettings';
import type { ProxyReport } from '@/ipc/proxyChecks';
import type { InstanceView } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { Disclosure } from '@/ui/Disclosure';
import styles from './ProxyCapsule.module.css';
import { ProxyLocationEditor } from './ProxyLocationEditor';

interface ProxyRegionDetailsProps {
  view: InstanceView;
  /** The last test, when it confirmed the exit the account uses now. */
  report: ProxyReport | undefined;
  estimatedLabel: string | null;
  correctionLabel: string | null;
  now: number;
}

/** Where the exit IP seems to be, the account's own time zone and region, and their fixes. */
export function ProxyRegionDetails({
  view,
  report,
  estimatedLabel,
  correctionLabel,
  now,
}: ProxyRegionDetailsProps) {
  const { t } = useTranslation();
  const format = useFormat();
  const { timezone, locale } = view.instance.environment;
  const isAwaited = awaitsTimezone(view.instance);
  const parts = localeParts(locale);
  const source = report?.location?.source;
  let localTime = '—';
  let language = locale;
  try {
    localTime = new Intl.DateTimeFormat(format.locale, {
      timeZone: timezone,
      month: '2-digit',
      day: '2-digit',
      hour: '2-digit',
      minute: '2-digit',
      hourCycle: 'h23',
    }).format(now);
    language =
      new Intl.DisplayNames([format.locale], { type: 'language' }).of(parts.language) ?? locale;
  } catch {
    // Keep valid system settings visible even when this WebView lacks a display name.
  }

  return (
    <Disclosure title={t('workspace.geo.title')} className={styles.region} level={3}>
      <div className={styles.regionBody}>
        <dl className={styles.facts}>
          <dt>{t('workspace.geo.estimate')}</dt>
          <dd title={estimatedLabel ?? undefined}>{estimatedLabel ?? '—'}</dd>
          {correctionLabel && (
            <>
              <dt>{t('workspace.geo.manual')}</dt>
              <dd title={correctionLabel}>{correctionLabel}</dd>
            </>
          )}
          <dt>{t('workspace.geo.timezone')}</dt>
          {isAwaited ? (
            <dd>{t('accountSettings.environmentEditor.awaitsProxy')}</dd>
          ) : (
            <dd className="mono" title={timezone}>
              {timezone}
            </dd>
          )}
          <dt>{t('workspace.geo.systemRegion')}</dt>
          <dd>{parts.country ? format.country(parts.country) : '—'}</dd>
          <dt>{t('workspace.geo.time')}</dt>
          <dd className="tabular">{isAwaited ? '—' : localTime}</dd>
          <dt>{t('workspace.geo.language')}</dt>
          <dd>{language}</dd>
        </dl>
        <p className={styles.note}>
          {source ? t('workspace.geo.source', { source }) : t('workspace.geo.unknown')}
        </p>
        {!isProxyHidden(view) && (
          <ProxyLocationEditor
            key={`${view.instance.id}:${report?.exitIp ?? ''}`}
            view={view}
            report={report}
          />
        )}
        <section className={styles.environment} aria-label={t('workspace.geo.quickSettings')}>
          <h4>{t('workspace.geo.quickSettings')}</h4>
          <EnvironmentSettings key={view.instance.id} view={view} compact />
        </section>
      </div>
    </Disclosure>
  );
}
