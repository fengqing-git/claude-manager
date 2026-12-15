import { CirclePause } from 'lucide-react';
import { useId } from 'react';
import { Meter } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import type { PluginUsage } from '@/ipc/types';
import { useFormat, useNow } from '@/lib/useFormat';
import { SettingsGroup, SettingsRow } from '@/ui/SettingsGroup';
import styles from './UsageViews.module.css';

function levelOf(percent: number): 'normal' | 'near' | 'full' {
  if (percent >= 95) return 'full';
  return percent >= 80 ? 'near' : 'normal';
}

/** A share of a whole: its value, and a quiet bar that turns amber, then red, near the end. */
function Share({
  labelId,
  percent,
  value,
  valueLabel = value,
}: {
  labelId: string;
  percent: number;
  value: string;
  valueLabel?: string;
}) {
  const filled = Math.min(100, Math.max(0, percent));
  return (
    <Meter
      aria-labelledby={labelId}
      value={filled}
      valueLabel={valueLabel}
      className={styles.meter}
    >
      <span className={styles.value}>{value}</span>
      <span className={styles.track} aria-hidden="true">
        <span
          className={styles.fill}
          data-level={levelOf(filled)}
          style={{ width: `${filled}%` }}
        />
      </span>
    </Meter>
  );
}

function Times({ count }: { count: number }) {
  const { t } = useTranslation();
  return (
    <span className={styles.value} data-tone={count > 0 ? 'warn' : undefined}>
      {t('devTools.times', { count })}
    </span>
  );
}

/**
 * What the plugin costs now and what it is allowed, then how often it stopped by itself and
 * left the app's calls unanswered.
 */
export function ResourcesView({ usage }: { usage: PluginUsage }) {
  const { t } = useTranslation();
  const format = useFormat();
  const now = useNow(10_000);
  const cpuId = useId();
  const memoryId = useId();
  const { cpuPercent, memoryBytes, memoryLimitBytes, busyLimitMs } = usage.resources;
  const { runningSince, lastRestart, restarts, timeouts } = usage.resources;
  const size = (bytes: number) => {
    const { value, unit } = format.meterSize(bytes);
    return `${value} ${unit}`;
  };
  const percents = new Intl.NumberFormat(format.locale, {
    style: 'percent',
    maximumFractionDigits: 1,
  });
  const percent = (share: number) => percents.format(share / 100);
  const unknown = (
    <span className={styles.muted}>
      {runningSince === null ? '—' : t('devTools.resources.measuring')}
    </span>
  );

  return (
    <div className={styles.stack}>
      <p className={styles.since}>
        {t('devTools.usage.since', { time: format.clock(usage.since, now) })}
      </p>
      {runningSince === null && (
        <p className={styles.notice}>
          <CirclePause aria-hidden="true" />
          {t('devTools.resources.notRunning')}
        </p>
      )}
      <SettingsGroup>
        <SettingsRow label={t('devTools.resources.cpu')} labelId={cpuId}>
          {cpuPercent === null ? (
            unknown
          ) : (
            <Share labelId={cpuId} percent={cpuPercent} value={percent(cpuPercent)} />
          )}
        </SettingsRow>
        <SettingsRow label={t('devTools.resources.memory')} labelId={memoryId}>
          {memoryBytes === null ? (
            unknown
          ) : memoryLimitBytes === null ? (
            <span className={styles.value}>{size(memoryBytes)}</span>
          ) : (
            <Share
              labelId={memoryId}
              percent={(memoryBytes / memoryLimitBytes) * 100}
              value={size(memoryBytes)}
              valueLabel={t('devTools.resources.memoryOfLimit', {
                used: size(memoryBytes),
                limit: size(memoryLimitBytes),
              })}
            />
          )}
        </SettingsRow>
        <SettingsRow label={t('devTools.resources.memoryLimit')}>
          <span className={styles.value}>
            {memoryLimitBytes === null ? t('devTools.noLimit') : size(memoryLimitBytes)}
          </span>
        </SettingsRow>
        <SettingsRow label={t('devTools.resources.busyLimit')}>
          <span className={styles.value}>
            {busyLimitMs === null
              ? t('devTools.noLimit')
              : t('devTools.resources.milliseconds', { count: busyLimitMs })}
          </span>
        </SettingsRow>
        <SettingsRow label={t('devTools.resources.uptime')}>
          {runningSince === null ? (
            unknown
          ) : (
            <span className={styles.value}>
              {format.duration(now - new Date(runningSince).getTime())}
            </span>
          )}
        </SettingsRow>
      </SettingsGroup>
      <SettingsGroup>
        <SettingsRow label={t('devTools.resources.restarts')}>
          <Times count={restarts} />
        </SettingsRow>
        {lastRestart && (
          <SettingsRow
            label={t('devTools.resources.lastRestart')}
            description={format.clock(lastRestart.at, now)}
            layout="stacked"
          >
            <p className={styles.reason}>{lastRestart.reason}</p>
          </SettingsRow>
        )}
        <SettingsRow label={t('devTools.resources.timeouts')}>
          <Times count={timeouts} />
        </SettingsRow>
      </SettingsGroup>
    </div>
  );
}
