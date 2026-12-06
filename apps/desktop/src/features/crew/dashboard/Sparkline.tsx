import { useMemo } from 'react';
import type { AxisPoint } from './dashboardModel';
import styles from './MetricTile.module.css';
import { type Frame, plot } from './plot';

const FRAME: Frame = { width: 60, height: 26, inset: { top: 4, right: 4, bottom: 4, left: 1 } };

/** A trend at a glance: the line in a quiet ink, today's reading in the accent. */
export function Sparkline({ axis }: { axis: readonly AxisPoint[] }) {
  const plotted = useMemo(() => plot(axis, FRAME), [axis]);
  const today = plotted.spots.at(-1);
  return (
    <svg
      className={styles.spark}
      width={FRAME.width}
      height={FRAME.height}
      viewBox={`0 0 ${FRAME.width} ${FRAME.height}`}
      aria-hidden="true"
    >
      {plotted.lines.map((line) => (
        <path key={line} className={styles.sparkLine} d={line} />
      ))}
      {plotted.lone.map((spot) => (
        <circle key={spot.x} className={styles.sparkLone} cx={spot.x} cy={spot.y} r={1.5} />
      ))}
      {today && <circle className={styles.sparkNow} cx={today.x} cy={today.y} r={2.75} />}
    </svg>
  );
}
