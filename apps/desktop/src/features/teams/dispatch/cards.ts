// Whether a task still waits on the person's suggestion card. The daemon keeps a task whose card
// was put aside waiting (`needs_owner`), but the card no longer asks anything: such a task says
// so and no longer counts as needing the person.
import type { TeamJob } from '@/ipc/types';

/**
 * The team's open cards by id; undefined while they are not known (not read yet, or a daemon
 * older than dispatch), when a waiting task is taken at its word.
 */
export type OpenCards = ReadonlySet<string> | undefined;

const waitsOnCard = (job: Pick<TeamJob, 'state' | 'waiting'>) =>
  (job.state === 'queued' || job.state === 'changes_requested') &&
  job.waiting?.reason === 'needs_owner';

/** It waits on a card that still asks the person. */
export function isOnOpenCard(job: Pick<TeamJob, 'state' | 'waiting' | 'place'>, open: OpenCards) {
  if (!waitsOnCard(job)) return false;
  const card = job.place?.placement?.suggestion;
  return open === undefined || (card !== undefined && open.has(card));
}

/** It waits on a card the person put aside earlier, or one gone: nothing is asked of them now. */
export function isOnSetAsideCard(
  job: Pick<TeamJob, 'state' | 'waiting' | 'place'>,
  open: OpenCards,
) {
  return waitsOnCard(job) && !isOnOpenCard(job, open);
}
