// The 即時動態 column: the team's feed, newest first, split into what happens now and before.
import type { TeamActivity } from '@/ipc/types';

/** An entry this recent is 「現在」. */
const NOW_MS = 10 * 60_000;
/** Entries the column shows at most. */
export const SHOWN_ENTRIES = 40;

export interface FeedGroups {
  now: TeamActivity[];
  earlier: TeamActivity[];
}

export function feedGroups(
  entries: readonly TeamActivity[] | undefined,
  now: number,
  filter: (entry: TeamActivity) => boolean = () => true,
): FeedGroups {
  const newest = [...(entries ?? [])].filter(filter).reverse().slice(0, SHOWN_ENTRIES);
  const isRecent = (entry: TeamActivity) => now - Date.parse(entry.at) < NOW_MS;
  return { now: newest.filter(isRecent), earlier: newest.filter((entry) => !isRecent(entry)) };
}

/** The entries about one task, oldest first: its 經過. */
export function jobActivity(entries: readonly TeamActivity[] | undefined, job: string) {
  return (entries ?? []).filter((entry) => entry.job === job);
}
