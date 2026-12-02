// What a task offers the person to do, and how a message reaches it.
import type { ChatRef, CrewDelivery, CrewSent, CrewTask } from '@/ipc/types';

export interface TaskOffers {
  canStop: boolean;
  canGoOn: boolean;
  canMerge: boolean;
  canClose: boolean;
  canMove: boolean;
}

export function offersOf(task: CrewTask): TaskOffers {
  const { state } = task;
  const isOver = state === 'stopped' || state === 'done';
  return {
    canStop: state === 'working' || state === 'asking' || state === 'waiting',
    canGoOn: state === 'stopped',
    canMerge: state === 'done',
    canClose: isOver || state === 'waiting',
    canMove: state !== 'closed',
  };
}

/** It changed something of its own to take in, rather than only looked. */
export function hasWorkToMerge(task: CrewTask): boolean {
  return task.workspace === 'own' && task.branch !== undefined;
}

/** When a message sent now would be read, as the daemon's receipt will say. */
export function expectedDelivery(task: CrewTask): CrewDelivery {
  switch (task.state) {
    case 'working':
      return task.input.isLive ? 'next_step' : 'turn_end';
    case 'waiting':
      return 'with_start';
    default:
      return 'resumes';
  }
}

/** A receipt in the composer: what happened to the message just sent. */
export interface Receipt {
  id: string;
  when: CrewDelivery;
  isFailed: boolean;
}

export function receiptOf(sent: CrewSent): Receipt {
  return { id: sent.id, when: sent.when, isFailed: sent.state === 'failed' };
}

/** Where an account's conversation on the task is read: live, else its record. */
export function chatOf(task: CrewTask): ChatRef | undefined {
  if (task.chat) return task.chat;
  if (!task.session || !('account' in task.worker)) return undefined;
  return { instance: task.worker.account, session: task.session };
}
