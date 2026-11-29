import type { TFunction } from 'i18next';
import type { TeamJob, TeamJobState, TeamQuestion } from '@/ipc/types';

/** Who a question waits on, which 待回答 always says: 「等你回答」 or 「等主帳號回答」. */
export type Asks = TeamQuestion['to'];

/**
 * The question a task waits on: open while it is 待回答, and already there in the moment its
 * run stops to ask (`pausing`).
 */
export function questionOf(job: TeamJob): TeamQuestion | null {
  if (job.state !== 'waiting_answer' && job.state !== 'pausing') return null;
  return job.question ?? null;
}

/** Who a task's question waits on, while it waits on one. */
export const asksOf = (job: TeamJob): Asks | undefined =>
  job.state === 'waiting_answer' ? (job.question?.to ?? 'owner') : undefined;

/** The person is the one asked: 「回答」 is theirs to press. */
export const asksOwner = (job: TeamJob): boolean => questionOf(job)?.to === 'owner';

/** The state's word; a question says who it waits on. */
export function stateWord(t: TFunction, state: TeamJobState, asks?: Asks): string {
  if (state === 'waiting_answer') {
    return t(asks === 'main' ? 'teamChat.state.waitingMain' : 'teamChat.state.waitingYou');
  }
  return t(`team.state.${state}`);
}
