import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { CrewMetric } from '@/ipc/types';
import { useFormat } from '@/lib/useFormat';
import { SegmentedControl } from '@/ui/SegmentedControl';
import { useWhen } from '../useWhen';
import {
  type AxisPoint,
  type Change,
  formatChange,
  formatDay,
  formatExact,
} from './dashboardModel';
import { MetricChart } from './MetricChart';
import styles from './MetricDetail.module.css';
import { MetricTable } from './MetricTable';

type View = 'chart' | 'table';

/**
 * One number up close: its value and how it moved since yesterday, its last 30 days as a chart
 * or a table, which way is better and when it was read.
 */
export function MetricDetail({
  metric,
  axis,
  change,
  readAt,
}: {
  metric: CrewMetric;
  axis: readonly AxisPoint[];
  change: Change | undefined;
  readAt: string | undefined;
}) {
  const { t } = useTranslation();
  const { locale } = useFormat();
  const when = useWhen();
  const [view, setView] = useState<View>('chart');
  const [active, setActive] = useState<number | null>(null);
  const point = active === null ? undefined : axis[active];
  const value = point ? point.value : metric.value;
  const about = [
    metric.better && t(`crew.dashboard.better.${metric.better}`),
    readAt && t('crew.dashboard.readAt', { time: when.clock(readAt) }),
  ].filter(Boolean);

  return (
    <div className={styles.detail}>
      <div className={styles.top}>
        <h3 className={styles.name}>{metric.label}</h3>
        <SegmentedControl
          aria-label={t('crew.dashboard.view')}
          value={view}
          onChange={(next) => {
            setActive(null);
            setView(next);
          }}
          segments={[
            { id: 'chart', label: t('crew.dashboard.chart') },
            { id: 'table', label: t('crew.dashboard.table') },
          ]}
          className={styles.views}
        />
      </div>
      <div className={styles.reading}>
        <span className={styles.big}>{value === undefined ? '–' : formatExact(value, locale)}</span>
        {value !== undefined && metric.unit && <span className={styles.unit}>{metric.unit}</span>}
        {point ? (
          <span className={styles.on}>
            {point.value === undefined
              ? `${formatDay(point.day, locale)} · ${t('crew.dashboard.none')}`
              : formatDay(point.day, locale)}
          </span>
        ) : (
          change && (
            <span className={styles.change} data-tone={change.tone}>
              {t('crew.dashboard.change', { change: formatChange(change.by, locale) })}
            </span>
          )
        )}
      </div>
      {view === 'chart' ? (
        <MetricChart axis={axis} unit={metric.unit} active={active} onActive={setActive} />
      ) : (
        <MetricTable axis={axis} unit={metric.unit} />
      )}
      {about.length > 0 && <p className={styles.about}>{about.join(' · ')}</p>}
    </div>
  );
}
