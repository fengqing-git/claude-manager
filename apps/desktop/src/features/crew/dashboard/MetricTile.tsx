import { useMemo } from 'react';
import { Button, DialogTrigger } from 'react-aria-components';
import { useTranslation } from 'react-i18next';
import type { CrewMetric } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { Popover } from '@/ui/Popover';
import { axisOf, changeOf, formatChange, formatValue, withUnit } from './dashboardModel';
import { MetricDetail } from './MetricDetail';
import detailStyles from './MetricDetail.module.css';
import styles from './MetricTile.module.css';
import { Sparkline } from './Sparkline';

/** One number of the dashboard: its name, value, change since yesterday and trend; pressed, its days. */
export function MetricTile({
  metric,
  today,
  readAt,
}: {
  metric: CrewMetric;
  /** This computer's day, as the daemon writes days. */
  today: string;
  readAt: string | undefined;
}) {
  const { t } = useTranslation();
  const { locale } = useFormat();
  const axis = useMemo(() => axisOf(metric, today), [metric, today]);
  const change = changeOf(metric, today);
  const value = formatValue(metric.value, locale);
  const moved = change && formatChange(change.by, locale);
  const words = { label: metric.label, value: withUnit(value, metric.unit) };
  return (
    <DialogTrigger>
      <Button
        className={styles.tile}
        aria-label={
          moved
            ? t('crew.dashboard.tileChange', { ...words, change: moved })
            : t('crew.dashboard.tile', words)
        }
      >
        <span className={styles.label}>{metric.label}</span>
        <span className={styles.reading}>
          <span className={styles.value}>{value}</span>
          {metric.unit && <span className={styles.unit}>{metric.unit}</span>}
          {change && (
            <span className={styles.change} data-tone={change.tone}>
              {moved}
            </span>
          )}
        </span>
        <Sparkline axis={axis} />
      </Button>
      <Popover
        placement="bottom start"
        className={detailStyles.popover}
        aria-label={metric.label}
        data-crew-glass=""
      >
        <MetricDetail metric={metric} axis={axis} change={change} readAt={readAt} />
      </Popover>
    </DialogTrigger>
  );
}
