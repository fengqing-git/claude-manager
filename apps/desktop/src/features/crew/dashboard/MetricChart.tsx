import { type KeyboardEvent, type PointerEvent, useMemo } from 'react';
import { useTranslation } from 'react-i18next';
import { useFormat } from '@/lib/useFormat';
import { type AxisPoint, formatDay, formatExact, formatValue, withUnit } from './dashboardModel';
import styles from './MetricDetail.module.css';
import { type Frame, nearestDay, type Plotted, plot } from './plot';

const FRAME: Frame = { width: 248, height: 112, inset: { top: 8, right: 6, bottom: 8, left: 6 } };
const TOP = FRAME.inset.top;
const BOTTOM = FRAME.height - FRAME.inset.bottom;
const WEEK = 7;

const share = (y: number) => `${(y / FRAME.height) * 100}%`;

/** Hairlines at the highest and the lowest value; one across the middle when they are equal. */
function marksOf(range: Plotted['range']): { y: number; value: number }[] {
  if (!range) return [];
  if (range.high === range.low) return [{ y: (TOP + BOTTOM) / 2, value: range.high }];
  return [
    { y: TOP, value: range.high },
    { y: BOTTOM, value: range.low },
  ];
}

/**
 * A trend over the last 30 days, its lowest and highest values marked at the side. A crosshair
 * follows the pointer, or the arrow keys, to a day; what was read on it is said above the chart.
 */
export function MetricChart({
  axis,
  unit,
  active,
  onActive,
}: {
  axis: readonly AxisPoint[];
  unit: string | undefined;
  /** The day the crosshair is on, by its place in `axis`. */
  active: number | null;
  onActive: (index: number | null) => void;
}) {
  const { t } = useTranslation();
  const { locale } = useFormat();
  const plotted = useMemo(() => plot(axis, FRAME), [axis]);
  const last = axis.length - 1;
  const shown = active ?? last;
  const pick = (index: number) => onActive(Math.min(last, Math.max(0, index)));

  const pointText = (index: number) => {
    const point = axis[index];
    if (!point) return '';
    return t('crew.dashboard.point', {
      day: formatDay(point.day, locale),
      value:
        point.value === undefined
          ? t('crew.dashboard.none')
          : withUnit(formatExact(point.value, locale), unit),
    });
  };

  const follow = (event: PointerEvent<HTMLDivElement>) => {
    const box = event.currentTarget.getBoundingClientRect();
    if (box.width === 0) return;
    pick(nearestDay(((event.clientX - box.left) / box.width) * FRAME.width, axis.length, FRAME));
  };

  const step = (event: KeyboardEvent<HTMLDivElement>) => {
    const moves: Partial<Record<string, number>> = {
      ArrowLeft: shown - 1,
      ArrowRight: shown + 1,
      PageUp: shown - WEEK,
      PageDown: shown + WEEK,
      Home: 0,
      End: last,
    };
    const next = moves[event.key];
    if (next === undefined) return;
    event.preventDefault();
    pick(next);
  };

  const marks = marksOf(plotted.range);
  const crossAt = active === null ? undefined : plotted.xs[active];
  const spot = plotted.spots[shown];
  const first = axis[0];

  return (
    <div className={styles.chart}>
      <div
        role="slider"
        tabIndex={0}
        aria-label={t('crew.dashboard.days')}
        aria-orientation="horizontal"
        aria-valuemin={0}
        aria-valuemax={last}
        aria-valuenow={shown}
        aria-valuetext={pointText(shown)}
        className={styles.scrub}
        onPointerMove={follow}
        onPointerDown={follow}
        onPointerLeave={() => onActive(null)}
        onFocus={() => onActive(shown)}
        onBlur={() => onActive(null)}
        onKeyDown={step}
      >
        <svg
          className={styles.plot}
          width={FRAME.width}
          height={FRAME.height}
          viewBox={`0 0 ${FRAME.width} ${FRAME.height}`}
          aria-hidden="true"
        >
          {marks.map((mark) => (
            <line
              key={mark.y}
              className={styles.grid}
              x1={0}
              x2={FRAME.width}
              y1={mark.y}
              y2={mark.y}
            />
          ))}
          {plotted.areas.map((area) => (
            <path key={area} className={styles.area} d={area} />
          ))}
          {plotted.lines.map((line) => (
            <path key={line} className={styles.line} d={line} />
          ))}
          {plotted.lone.map((each) => (
            <circle key={each.x} className={styles.lone} cx={each.x} cy={each.y} r={2.5} />
          ))}
          {crossAt !== undefined && (
            <line className={styles.cross} x1={crossAt} x2={crossAt} y1={0} y2={FRAME.height} />
          )}
          {spot && <circle className={styles.dot} cx={spot.x} cy={spot.y} r={4} />}
        </svg>
      </div>
      <div className={styles.ticks} aria-hidden="true">
        {marks.map((mark) => (
          <span key={mark.y} className={styles.tick} style={{ top: share(mark.y) }}>
            {formatValue(mark.value, locale)}
          </span>
        ))}
      </div>
      <div className={styles.days} aria-hidden="true">
        <span>{first && formatDay(first.day, locale, 'short')}</span>
        <span>{t('crew.dashboard.today')}</span>
      </div>
    </div>
  );
}
