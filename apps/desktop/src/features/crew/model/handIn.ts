// A task's hand-in to the project's merge queue (docs/crew.md), as the rail says it.
import type { TFunction } from 'i18next';
import type { CrewTask } from '@/ipc/types';
import type { StateWords } from './words';

type Handed = Pick<CrewTask, 'state' | 'handIn' | 'settledAt'>;

/**
 * Whether the daemon keeps the task as it is for its hand-in: no close, move, send or merge. A
 * merged one that a task which went on again left behind holds nothing.
 */
export function isHandInPending({ state, handIn, settledAt }: Handed): boolean {
  if (state === 'closed' || !handIn) return false;
  switch (handIn.state) {
    case 'sending':
    case 'queued':
    case 'verifying':
      return true;
    case 'merged':
      return settledAt !== undefined && settledAt <= handIn.at;
    case 'rejected':
    case 'withdrawn':
      return false;
  }
}

/**
 * Why what the queue merged cannot be taken in on this computer yet (not pulled, a conflict);
 * undefined where nothing is in the way. It keeps trying.
 */
export function takeInProblem(task: Handed): string | undefined {
  return task.handIn?.state === 'merged' && isHandInPending(task) ? task.handIn.reason : undefined;
}

/**
 * What a done task's line says of its hand-in; null once there is nothing to say of it, such as
 * a turned-down one its member has reported again since. `isBrief` leaves the reason out.
 */
export function handInWords(task: CrewTask, t: TFunction, isBrief = false): StateWords | null {
  const { handIn } = task;
  if (task.state !== 'done' || !handIn) return null;
  const quiet = (text: string): StateWords => ({ text, tone: 'quiet' });
  switch (handIn.state) {
    case 'sending':
      return quiet(t('crewRail.handIn.sending'));
    case 'queued':
      if (handIn.byHand) {
        return task.next === 'you'
          ? { text: t('crewRail.handIn.byHandYou'), tone: 'you' }
          : quiet(t('crewRail.handIn.byHand'));
      }
      return quiet(
        handIn.position === undefined
          ? t('crewRail.handIn.queued')
          : t('crewRail.handIn.queuedAt', { position: handIn.position }),
      );
    case 'verifying':
      return quiet(t('crewRail.handIn.verifying'));
    case 'merged':
      if (!isHandInPending(task)) return null;
      return takeInProblem(task) === undefined
        ? { text: t('crewRail.handIn.merged'), tone: 'ok' }
        : quiet(t('crewRail.handIn.mergedNotHere'));
    case 'rejected': {
      if (task.settledAt !== undefined && task.settledAt > handIn.at) return null;
      const reason = isBrief ? '' : (handIn.reason ?? '').replace(/\s+/g, ' ').trim();
      return {
        text: reason ? t('crewRail.handIn.rejectedFor', { reason }) : t('crewRail.handIn.rejected'),
        tone: 'danger',
      };
    }
    case 'withdrawn':
      return null;
  }
}
