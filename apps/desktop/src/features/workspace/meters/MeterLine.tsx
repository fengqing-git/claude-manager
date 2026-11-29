import { useId, useMemo } from 'react';
import { type SparklineScale, sparklinePaths } from '@/lib/sparkline';
import { classNames } from '@/ui/classNames';
import styles from './MeterLine.module.css';

const WIDTH = 100;

/** A meter's recent history as a soft line over a fading area, drawn in the current color. */
export function MeterLine({
  values,
  capacity,
  scale,
  height,
  className,
}: {
  values: readonly number[];
  capacity: number;
  scale: SparklineScale;
  height: number;
  className?: string;
}) {
  const gradient = useId();
  const { line, area } = useMemo(() => {
    // One reading is a level, not a rise from nothing.
    const shown = values.length === 1 ? [values[0] ?? 0, values[0] ?? 0] : values;
    return sparklinePaths(shown, Math.max(capacity, shown.length, 2), WIDTH, height, scale);
  }, [values, capacity, height, scale]);
  return (
    <svg
      aria-hidden="true"
      className={classNames(styles.chart, className)}
      viewBox={`0 0 ${WIDTH} ${height}`}
      preserveAspectRatio="none"
    >
      <defs>
        <linearGradient id={gradient} x1="0" y1="0" x2="0" y2="1">
          <stop offset="0" stopColor="currentColor" stopOpacity="0.16" />
          <stop offset="1" stopColor="currentColor" stopOpacity="0" />
        </linearGradient>
      </defs>
      {values.length > 0 && <path className={styles.area} d={area} fill={`url(#${gradient})`} />}
      <path className={values.length > 0 ? styles.line : styles.baseline} d={line} />
    </svg>
  );
}
