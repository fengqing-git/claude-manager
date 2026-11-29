export interface SparklinePaths {
  line: string;
  area: string;
}

/** Keeps small traffic visible beside a burst, and a keep-alive from filling the chart. */
const MIN_SCALE = 16_000;

/**
 * Each value averaged with the few before it. Only earlier values count, so what is already
 * drawn keeps its shape as the line moves on, and second-by-second bursts become a calm curve.
 */
export function trailingAverage(values: readonly number[], window: number): number[] {
  let sum = 0;
  return values.map((value, index) => {
    sum += value;
    const leaving = index >= window ? (values[index - window] ?? 0) : 0;
    sum -= leaving;
    return sum / Math.min(index + 1, window);
  });
}

/**
 * Leaves out the stretch of nothing before the first activity, keeping at least `atLeast` values,
 * so a line that has just started fills its box rather than running flat for most of it.
 */
export function withoutLeadingZeros(values: readonly number[], atLeast: number): number[] {
  const first = values.findIndex((value) => value > 0);
  const start = first < 0 ? values.length : first;
  return values.slice(Math.min(start, Math.max(0, values.length - atLeast)));
}

function round(value: number): string {
  return String(Math.round(value * 100) / 100);
}

/** How values map onto the height: rates by default, or a level against a fixed top. */
export interface SparklineScale {
  /** The value at the top of the box; values above it are held at the top. */
  top?: number;
  /** Straight proportion instead of the square root, for levels such as memory. */
  isLinear?: boolean;
}

/**
 * A soft line through the values, newest at the right edge, in a box of `width` by `height`.
 * Fewer values than `capacity` leave the left of it flat, so a new series grows in from the
 * right. The square root keeps a quiet stretch readable next to a large spike.
 */
export function sparklinePaths(
  values: readonly number[],
  capacity: number,
  width: number,
  height: number,
  scale: SparklineScale = {},
): SparklinePaths {
  const stroke = 1;
  const usable = height - stroke * 2;
  const padded = [
    ...Array.from({ length: Math.max(0, capacity - values.length) }, () => 0),
    ...values.slice(-capacity),
  ];
  const top = scale.top ?? Math.max(MIN_SCALE, ...padded);
  const level = (value: number) => {
    const share = top > 0 ? Math.min(1, Math.max(0, value) / top) : 0;
    return scale.isLinear ? share : Math.sqrt(share);
  };
  const points = padded.map((value, index) => ({
    x: padded.length > 1 ? (index / (padded.length - 1)) * width : 0,
    y: height - stroke - level(value) * usable,
  }));
  const [first] = points;
  if (!first) return { line: '', area: '' };

  let line = `M${round(first.x)} ${round(first.y)}`;
  for (let index = 1; index < points.length; index += 1) {
    const before = points[index - 2] ?? points[index - 1] ?? first;
    const start = points[index - 1] ?? first;
    const end = points[index] ?? start;
    const after = points[index + 1] ?? end;
    // Catmull-Rom as a Bézier, held inside the box so a peak can't overshoot it.
    const hold = (y: number) => Math.min(height - stroke, Math.max(stroke, y));
    const c1x = start.x + (end.x - before.x) / 6;
    const c1y = hold(start.y + (end.y - before.y) / 6);
    const c2x = end.x - (after.x - start.x) / 6;
    const c2y = hold(end.y - (after.y - start.y) / 6);
    line += `C${round(c1x)} ${round(c1y)} ${round(c2x)} ${round(c2y)} ${round(end.x)} ${round(end.y)}`;
  }
  return { line, area: `${line}L${round(width)} ${round(height)}L0 ${round(height)}Z` };
}
