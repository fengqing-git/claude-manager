// Where a trend's days fall in a chart of a given size: a missing day breaks the line.
import type { AxisPoint } from './dashboardModel';

export interface Frame {
  width: number;
  height: number;
  /** Room kept clear inside each edge, for the stroke and the dots. */
  inset: { top: number; right: number; bottom: number; left: number };
}

export interface Spot {
  x: number;
  y: number;
}

export interface Plotted {
  /** Each day's x. */
  xs: number[];
  /** Each day's spot, where it was read. */
  spots: (Spot | undefined)[];
  /** One path per run of days read one after another. */
  lines: string[];
  /** The same runs closed down to the bottom, for a faint wash under them. */
  areas: string[];
  /** Days read with neither neighbour read: too short for a line, drawn as dots. */
  lone: Spot[];
  /** The lowest and highest value, at the bottom and the top. */
  range?: { low: number; high: number };
}

const round = (value: number) => Math.round(value * 100) / 100;

export function plot(axis: readonly AxisPoint[], { width, height, inset }: Frame): Plotted {
  const values = axis.flatMap((point) => (point.value === undefined ? [] : [point.value]));
  const low = Math.min(...values);
  const high = Math.max(...values);
  const across = width - inset.left - inset.right;
  const down = height - inset.top - inset.bottom;
  const last = axis.length - 1;
  const xOf = (index: number) =>
    round(inset.left + (last > 0 ? (index / last) * across : across / 2));
  const yOf = (value: number) =>
    round(inset.top + (high > low ? ((high - value) / (high - low)) * down : down / 2));

  const xs = axis.map((_, index) => xOf(index));
  const spots = axis.map((point, index) =>
    point.value === undefined ? undefined : { x: xs[index] ?? 0, y: yOf(point.value) },
  );
  const runs: Spot[][] = [];
  let run: Spot[] = [];
  for (const spot of spots) {
    if (spot) {
      run.push(spot);
      continue;
    }
    if (run.length > 0) runs.push(run);
    run = [];
  }
  if (run.length > 0) runs.push(run);

  const bottom = round(height - inset.bottom);
  const path = (each: Spot[]) =>
    each.map((spot, index) => `${index === 0 ? 'M' : 'L'}${spot.x},${spot.y}`).join('');
  const long = runs.filter((each) => each.length > 1);
  return {
    xs,
    spots,
    lines: long.map(path),
    areas: long.map((each) => {
      const first = each[0]?.x ?? 0;
      const end = each.at(-1)?.x ?? 0;
      return `M${first},${bottom}${path(each).replace('M', 'L')}L${end},${bottom}Z`;
    }),
    lone: runs.flatMap((each) => (each.length === 1 ? each : [])),
    ...(values.length > 0 ? { range: { low, high } } : {}),
  };
}

/** The day nearest to `x` across a frame of `count` days. */
export function nearestDay(x: number, count: number, { width, inset }: Frame): number {
  const last = count - 1;
  if (last <= 0) return 0;
  const across = width - inset.left - inset.right;
  const index = Math.round(((x - inset.left) / across) * last);
  return Math.min(last, Math.max(0, Number.isFinite(index) ? index : last));
}
