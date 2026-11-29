// 經過: a task's story from its handoff view and the team's feed, oldest first.
import type { TeamActivity, TeamExecutor, TeamHandoverCause, TeamJob } from '@/ipc/types';

export type TimelineTone = 'lead' | 'ok' | 'danger' | 'warn' | 'live' | 'quiet';

export type TimelineEvent =
  | { kind: 'dispatched'; at: string; first: string | null }
  | { kind: 'left'; at: string; name: string; cause: TeamHandoverCause }
  | { kind: 'took'; at: string; name: string; isKept: boolean; step: number | null }
  | { kind: 'activity'; at: string; entry: TeamActivity };

const SHOWN: ReadonlySet<TeamActivity['what']['kind']> = new Set([
  'checkpoint',
  'reported',
  'accepted',
  'sentBack',
  'failed',
  'cancelled',
  'asked',
  'limitWait',
  'messaged',
  'suggested',
  'rerouted',
  'unpinned',
  'crossReviewed',
  'escalated',
  'merged',
  'mergeStopped',
]);

export function timelineOf(
  job: TeamJob,
  executors: readonly TeamExecutor[],
  activity: readonly TeamActivity[],
): TimelineEvent[] {
  const events: TimelineEvent[] = [
    { kind: 'dispatched', at: job.createdAt, first: executors[0]?.worker.name ?? null },
  ];
  executors.forEach((executor, index) => {
    const previous = executors[index - 1];
    if (previous) {
      const done = Math.max(0, ...(previous.steps ?? []));
      events.push({
        kind: 'took',
        at: executor.from,
        name: executor.worker.name,
        isKept: previous.contextKept === true,
        step: done > 0 ? done + 1 : null,
      });
    }
    if (executor.to && executor.leftBecause) {
      events.push({
        kind: 'left',
        at: executor.to,
        name: executor.worker.name,
        cause: executor.leftBecause,
      });
    }
  });
  for (const entry of activity) {
    if (entry.job === job.id && SHOWN.has(entry.what.kind))
      events.push({ kind: 'activity', at: entry.at, entry });
  }
  return events.sort((first, second) => Date.parse(first.at) - Date.parse(second.at));
}

export function toneOf(event: TimelineEvent): TimelineTone {
  switch (event.kind) {
    case 'dispatched':
    case 'took':
      return 'lead';
    case 'left':
      return 'danger';
    case 'activity':
      switch (event.entry.what.kind) {
        case 'checkpoint':
        case 'reported':
        case 'accepted':
          return 'ok';
        case 'failed':
          return 'danger';
        case 'sentBack':
        case 'asked':
        case 'limitWait':
        case 'suggested':
          return 'warn';
        case 'rerouted':
          return 'lead';
        case 'merged':
          return 'ok';
        case 'mergeStopped':
          return 'warn';
        case 'crossReviewed': {
          const { outcome } = event.entry.what;
          return outcome === 'pass' ? 'ok' : outcome === 'changes' ? 'warn' : 'quiet';
        }
        case 'escalated':
          return event.entry.what.level >= 3 ? 'danger' : 'warn';
        default:
          return 'quiet';
      }
  }
}
