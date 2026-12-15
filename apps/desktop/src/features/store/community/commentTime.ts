import type { Format } from '@/lib/useFormat';

const WEEK = 7 * 24 * 3_600_000;

/** Recent times as 「3 天前」; older ones as a short date, 「12-02」, with the year when not this one. */
export function commentTime(at: string, now: number, format: Format): string {
  const date = new Date(at);
  if (now - date.getTime() < WEEK) return format.relative(at, now);
  const day = `${String(date.getMonth() + 1).padStart(2, '0')}-${String(date.getDate()).padStart(2, '0')}`;
  return date.getFullYear() === new Date(now).getFullYear() ? day : `${date.getFullYear()}-${day}`;
}
