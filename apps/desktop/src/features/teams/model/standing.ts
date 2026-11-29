// Where a task stands in a word, as its card, the plan and the members' tabs say it.
import { isQuotaWait } from '@/features/team/quotaModel';
import type { TeamJob } from '@/ipc/types';
import { isOnOpenCard, type OpenCards } from '../dispatch/cards';

export type CardStanding =
  | 'needsYou'
  | 'decide'
  | 'asksLead'
  | 'starting'
  | 'running'
  | 'resumed'
  | 'pausing'
  | 'paused'
  | 'quotaWait'
  | 'changes'
  | 'queued'
  | 'review'
  | 'done'
  | 'failed'
  | 'cancelled';

export type StandingTone = 'live' | 'warn' | 'ok' | 'danger' | 'quiet';

/** `open`: the team's open suggestion cards, for a task waiting on one (`dispatch/cards.ts`). */
export function cardStanding(job: TeamJob, open?: OpenCards): CardStanding {
  switch (job.state) {
    case 'waiting_answer':
      return job.question?.to === 'owner' ? 'needsYou' : 'asksLead';
    case 'starting':
      return 'starting';
    case 'working':
      return (job.place?.handovers ?? 0) > 0 ? 'resumed' : 'running';
    case 'pausing':
      return 'pausing';
    case 'paused':
      return 'paused';
    case 'changes_requested':
      return 'changes';
    case 'queued':
      // Nobody in the team can take it until the person acts on its suggestion card.
      if (isOnOpenCard(job, open)) return 'decide';
      return isQuotaWait(job) ? 'quotaWait' : 'queued';
    case 'review':
      return 'review';
    case 'done':
      return 'done';
    case 'failed':
      return 'failed';
    case 'cancelled':
      return 'cancelled';
  }
}

const TONES: Readonly<Record<CardStanding, StandingTone>> = {
  needsYou: 'warn',
  decide: 'warn',
  asksLead: 'live',
  starting: 'live',
  running: 'live',
  resumed: 'live',
  pausing: 'warn',
  paused: 'warn',
  quotaWait: 'warn',
  changes: 'live',
  queued: 'quiet',
  review: 'ok',
  done: 'ok',
  failed: 'danger',
  cancelled: 'quiet',
};

export const standingTone = (standing: CardStanding): StandingTone => TONES[standing];
