// How near a question of 駕駛員's is to its due time (docs/crew.md〈問使用者〉), as the daemon
// reminds of it: within the last hour, or the last quarter of the time it had when that is
// shorter, it is due soon.
const SOON_MS = 60 * 60_000;

export type DueStage = 'later' | 'soon' | 'overdue';

export function dueStageOf(due: string, askedAt: string, now: number): DueStage {
  const end = Date.parse(due);
  if (now >= end) return 'overdue';
  const before = Math.min(SOON_MS, (end - Date.parse(askedAt)) / 4);
  return now >= end - before ? 'soon' : 'later';
}
