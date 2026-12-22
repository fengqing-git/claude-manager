import { LIMITS, type PointerPoint } from './protocol';

/**
 * Milliseconds from one point Linux is given to the next: 125 a second, as most mice send. Each
 * one wakes the app in Linux up, and a mouse of a thousand would keep it busy for nothing.
 */
const POINT_GAP = 8;
/** Points waiting for a shell that hangs; with more, only evenly spread ones stay. */
const MAX_WAITING_POINTS = 1024;

/** Adds a point to a trail that waits for the shell. */
export function extend(trail: PointerPoint[], point: PointerPoint): PointerPoint[] {
  trail.push(point);
  const [first] = trail;
  if (!first || trail.length < MAX_WAITING_POINTS) return trail;
  return spread(trail, first.time, point.time, MAX_WAITING_POINTS / 2);
}

/**
 * The points of a trail Linux is given: all of them, or evenly spread ones when the mouse sends
 * more. None is moved or made up. `after` is the time of the point Linux had last, `end` that of
 * the newest one, which always goes along.
 */
export function thin(trail: PointerPoint[], after: number, end: number): PointerPoint[] {
  const [first] = trail;
  if (!first) return trail;
  // After a rest the way starts with its first point.
  const start = Math.max(after, first.time - POINT_GAP);
  const fitting = Math.round((end - start) / POINT_GAP) - 1;
  return spread(trail, start, end, Math.min(LIMITS.pointerTrail, Math.max(0, fitting)));
}

/** At most `room` points of a trail, evenly spread in time between `start` and `end`. */
function spread(trail: PointerPoint[], start: number, end: number, room: number): PointerPoint[] {
  if (trail.length <= room) return trail;
  const step = (end - start) / (room + 1);
  const kept: PointerPoint[] = [];
  let mark = 1;
  for (const [index, point] of trail.entries()) {
    if (kept.length === room) break;
    // Each mark takes the point nearest to it.
    const following = trail[index + 1]?.time ?? end;
    if ((point.time + following) / 2 < start + mark * step) continue;
    kept.push(point);
    mark = Math.max(mark, Math.floor((point.time - start) / step)) + 1;
  }
  return kept;
}
