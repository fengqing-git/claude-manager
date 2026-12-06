import { useId } from 'react';
import { useTranslation } from 'react-i18next';
import { useFormat } from '@/lib/useFormat';
import { type AxisPoint, formatDay, formatExact, withUnit } from './dashboardModel';
import styles from './MetricDetail.module.css';

/** The chart's days as a table, newest first: every value without pointing at it. */
export function MetricTable({
  axis,
  unit,
}: {
  axis: readonly AxisPoint[];
  unit: string | undefined;
}) {
  const { t } = useTranslation();
  const { locale } = useFormat();
  const captionId = useId();
  const rows = axis
    .flatMap((point) => (point.value === undefined ? [] : [{ day: point.day, value: point.value }]))
    .reverse();
  return (
    // biome-ignore lint/a11y/noNoninteractiveTabindex: it scrolls, so the keyboard must reach it.
    <section className={styles.tableScroll} aria-labelledby={captionId} tabIndex={0}>
      <table className={styles.table}>
        <caption id={captionId} className="visually-hidden">
          {t('crew.dashboard.days')}
        </caption>
        <thead>
          <tr>
            <th scope="col">{t('crew.dashboard.day')}</th>
            <th scope="col">{t('crew.dashboard.value')}</th>
          </tr>
        </thead>
        <tbody>
          {rows.map((row) => (
            <tr key={row.day}>
              <th scope="row">{formatDay(row.day, locale)}</th>
              <td>{withUnit(formatExact(row.value, locale), unit)}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </section>
  );
}
