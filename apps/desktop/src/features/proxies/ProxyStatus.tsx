import { useTranslation } from 'react-i18next';
import { isFailing, type ProxyReport } from '@/ipc/proxyChecks';
import type { ProxyHealth } from '@/ipc/types';
import { useFormat, useNow } from '@/lib/useFormat';
import { classNames } from '@/ui/classNames';
import type { StatusTone } from '@/ui/StatusDot';
import styles from './ProxyStatus.module.css';

export const HEALTH_TONES: Record<ProxyHealth, StatusTone> = {
  healthy: 'ok',
  degraded: 'warn',
  unknown: 'off',
  down: 'danger',
  authFailed: 'danger',
};

/** How the accounts using the proxy fare right now outranks the last test. */
export function proxyStateOf(report: ProxyReport | undefined, live: ProxyHealth): ProxyHealth {
  return live !== 'unknown' ? live : (report?.state ?? 'unknown');
}

/**
 * Where a proxy leads: 「日本」 over 「203.0.113.7 · 84 ms」 once tested, what goes wrong
 * while it fails, or 「尚未測試」.
 */
export function ProxyStatus({
  report,
  live = 'unknown',
  isChecking,
  className,
}: {
  report: ProxyReport | undefined;
  live?: ProxyHealth;
  isChecking: boolean;
  className?: string;
}) {
  const { t } = useTranslation();
  const format = useFormat();
  const now = useNow();
  const state = proxyStateOf(report, live);
  const failing = isFailing(state);
  const exit = report?.state === 'healthy' && !failing ? report : null;
  // A failure says when it was found; a working exit needs no date.
  const checkedAgo = report?.checkedAt
    ? t('proxyHealth.checkedAgo', { time: format.relative(report.checkedAt, now) })
    : null;

  const address = exit
    ? [
        exit.country ? exit.exitIp : null,
        exit.latencyMs !== null ? format.latency(exit.latencyMs) : null,
      ]
        .filter(Boolean)
        .join(' · ')
    : null;

  let first: string;
  let second: string | null = null;
  let tone: 'danger' | 'warn' | 'muted' | undefined;
  if (failing || state === 'degraded') {
    first = t(`proxyHealth.${state}`);
    tone = failing ? 'danger' : 'warn';
    second = address ?? (report?.state === state ? checkedAgo : null);
  } else if (exit) {
    first = exit.country ? format.country(exit.country) : (exit.exitIp ?? '');
    second = address;
  } else if (state === 'healthy') {
    first = t('proxyHealth.healthy');
  } else {
    first = t('proxies.untested');
    tone = 'muted';
  }
  // A proxy tested before keeps its last answer, quietly dimmed, until the new one comes.
  const isKnown = state !== 'unknown' || exit !== null;
  if (isChecking && !isKnown) {
    first = t('proxyHealth.checking');
    tone = 'muted';
  }

  return (
    <div
      className={classNames(styles.status, className)}
      data-checking={isChecking && isKnown ? true : undefined}
      aria-busy={isChecking || undefined}
    >
      <span key={`${tone}:${first}`} className={styles.first} data-tone={tone}>
        {first}
      </span>
      {second && (
        <span key={second} className={styles.second}>
          {second}
        </span>
      )}
    </div>
  );
}
